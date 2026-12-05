//! Linux side of MOOSE30: serial link, handshake, virtual network port,
//! heartbeats and the audio pump.

use std::{
    collections::HashMap,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc, Mutex, OnceLock, PoisonError, RwLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use nix::{
    fcntl::{FcntlArg, OFlag, fcntl},
    sys::termios::{self, BaudRate, ControlFlags, FlushArg, SetArg, SpecialCharacterIndices},
};

use crate::{
    LinkInfo, Moose30Config, adpcm,
    detect::{self, Candidate},
    ident,
    protocol::{
        CMD_HELLO, CMD_IDENT, CMD_LINK_STATE, Decoder, FRAME_AUDIO, FRAME_CTRL, FRAME_HEARTBEAT,
        FRAME_NET, MAX_PAYLOAD, encode_frame,
    },
    tx_queue::TxQueue,
};

const SCAN_INTERVAL: Duration = Duration::from_secs(1);
/// An FTDI port that did not answer HELLO is not probed again for this long.
const UNNAMED_RETRY: Duration = Duration::from_secs(30);
const HELLO_INTERVAL: Duration = Duration::from_millis(500);
/// The adapter boots in about a second; give it several HELLOs.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(4);
const HEARTBEAT_INTERVAL: Duration = Duration::from_millis(500);
/// Three missed adapter heartbeats end the link.
const LINK_TIMEOUT: Duration = Duration::from_millis(1_500);
const MONITOR_INTERVAL: Duration = Duration::from_millis(200);
const NETWORK_QUEUE_LIMIT: usize = 64;
const AUDIO_SAMPLE_RATE: &str = "48000";
/// 10 ms of 16-bit stereo at 48 kHz.
const AUDIO_CHUNK_BYTES: usize = 1_920;
/// Keep sending this long after the last non-silent chunk, then go quiet.
const SILENCE_HOLD: Duration = Duration::from_secs(1);

#[derive(Debug)]
struct Shared {
    config: Moose30Config,
    link: RwLock<Option<LinkInfo>>,
}

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
static GENERATION: AtomicU64 = AtomicU64::new(0);

pub(crate) fn start(config: &Moose30Config) -> Result<(), String> {
    if !config.enabled {
        tracing::info!("MOOSE30 adapter mode is disabled");
        return Ok(());
    }
    let shared = Arc::new(Shared {
        config: config.clone(),
        link: RwLock::new(None),
    });
    if SHARED.set(Arc::clone(&shared)).is_err() {
        return Err("MOOSE30 adapter mode was already started".to_owned());
    }
    thread::Builder::new()
        .name("prelude-moose30".into())
        .spawn(move || supervise(&shared))
        .map(|_| ())
        .map_err(|error| format!("starting the MOOSE30 supervisor failed: {error}"))
}

pub(crate) fn active() -> Option<LinkInfo> {
    SHARED
        .get()?
        .link
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

pub(crate) fn audio_output_device() -> Option<String> {
    let shared = SHARED.get()?;
    let linked = shared
        .link
        .read()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some();
    (shared.config.audio && linked && loopback_present())
        .then(|| shared.config.playback_device.clone())
}

fn loopback_present() -> bool {
    Path::new("/proc/asound/Loopback").exists()
}

fn publish(shared: &Shared, link: Option<LinkInfo>) {
    *shared.link.write().unwrap_or_else(PoisonError::into_inner) = link;
}

fn supervise(shared: &Shared) {
    let mut failed: HashMap<PathBuf, Instant> = HashMap::new();
    loop {
        let candidates = detect::find_candidates(
            Path::new("/sys"),
            Path::new("/dev"),
            shared.config.probe_any_ftdi,
        );
        for candidate in candidates {
            if !candidate.named
                && failed
                    .get(&candidate.tty)
                    .is_some_and(|when| when.elapsed() < UNNAMED_RETRY)
            {
                continue;
            }
            match run_session(shared, &candidate) {
                Ok(()) => {
                    tracing::info!(tty = %candidate.tty.display(), "MOOSE30 adapter link ended");
                    failed.remove(&candidate.tty);
                }
                Err(error) if candidate.named => {
                    tracing::warn!(tty = %candidate.tty.display(), %error, "MOOSE30 adapter did not link");
                }
                Err(error) => {
                    tracing::debug!(tty = %candidate.tty.display(), %error, "FTDI port is not a MOOSE30");
                    failed.insert(candidate.tty.clone(), Instant::now());
                }
            }
        }
        thread::sleep(SCAN_INTERVAL);
    }
}

/// Everything one linked adapter needs; dropped (and torn down) when the link ends.
struct Session {
    port: File,
    queue: Arc<TxQueue>,
    stop: Arc<AtomicBool>,
    epoch: Instant,
    last_rx_ms: Arc<AtomicU64>,
    tap: Arc<RwLock<Option<Arc<tun::Device>>>>,
    audio_child: Arc<Mutex<Option<Child>>>,
    threads: Vec<JoinHandle<()>>,
}

impl Session {
    fn ms_since_epoch(&self) -> u64 {
        u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn since_last_rx(&self) -> Duration {
        Duration::from_millis(
            self.ms_since_epoch()
                .saturating_sub(self.last_rx_ms.load(Ordering::Relaxed)),
        )
    }

    fn spawn(&mut self, name: &str, work: impl FnOnce() + Send + 'static) -> Result<(), String> {
        let handle = thread::Builder::new()
            .name(name.to_owned())
            .spawn(work)
            .map_err(|error| format!("starting {name} failed: {error}"))?;
        self.threads.push(handle);
        Ok(())
    }

    fn shutdown(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.queue.close();
        if let Some(mut child) = self
            .audio_child
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        *self.tap.write().unwrap_or_else(PoisonError::into_inner) = None;
        for handle in self.threads.drain(..) {
            let _ = handle.join();
        }
        let _ = self.port.flush();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn frame(frame_type: u8, payload: &[u8]) -> Vec<u8> {
    // Every caller passes at most MAX_PAYLOAD bytes.
    encode_frame(frame_type, payload).unwrap_or_default()
}

fn run_session(shared: &Shared, candidate: &Candidate) -> Result<(), String> {
    let config = &shared.config;
    let port = open_port(&candidate.tty, config.baud)?;
    let reader_port = port
        .try_clone()
        .map_err(|error| format!("duplicating the serial port failed: {error}"))?;
    let writer_port = port
        .try_clone()
        .map_err(|error| format!("duplicating the serial port failed: {error}"))?;
    let mut session = Session {
        port,
        queue: Arc::new(TxQueue::new(NETWORK_QUEUE_LIMIT)),
        stop: Arc::new(AtomicBool::new(false)),
        epoch: Instant::now(),
        last_rx_ms: Arc::new(AtomicU64::new(0)),
        tap: Arc::new(RwLock::new(None)),
        audio_child: Arc::new(Mutex::new(None)),
        threads: Vec::new(),
    };

    // Writer: one thread owns writes so frames never interleave.
    session.spawn("prelude-m30-tx", {
        let queue = Arc::clone(&session.queue);
        let stop = Arc::clone(&session.stop);
        let mut port = writer_port;
        move || {
            while !stop.load(Ordering::Acquire) {
                if let Some(bytes) = queue.pop(Duration::from_millis(100)) {
                    if let Err(error) = port.write_all(&bytes) {
                        tracing::warn!(%error, "writing to the MOOSE30 adapter failed");
                        stop.store(true, Ordering::Release);
                    }
                } else if queue.is_closed() {
                    break;
                }
            }
        }
    })?;

    // Reader: decodes frames and dispatches them.
    let (ident_sender, ident_receiver) = mpsc::channel::<Vec<u8>>();
    session.spawn("prelude-m30-rx", {
        let stop = Arc::clone(&session.stop);
        let last_rx_ms = Arc::clone(&session.last_rx_ms);
        let tap = Arc::clone(&session.tap);
        let epoch = session.epoch;
        let mut port = reader_port;
        move || {
            let mut decoder = Decoder::new();
            let mut buffer = [0_u8; 4_096];
            while !stop.load(Ordering::Acquire) {
                let count = match port.read(&mut buffer) {
                    Ok(count) => count, // 0 = 100 ms read timeout (VTIME)
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
                    Err(error) => {
                        tracing::warn!(%error, "reading from the MOOSE30 adapter failed");
                        stop.store(true, Ordering::Release);
                        break;
                    }
                };
                decoder.feed(&buffer[..count], |frame_type, payload| {
                    let now = u64::try_from(epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
                    last_rx_ms.store(now, Ordering::Relaxed);
                    match (frame_type, payload.first()) {
                        (FRAME_NET, _) => {
                            let device = tap.read().unwrap_or_else(PoisonError::into_inner).clone();
                            if let Some(device) = device {
                                let _ = device.send(payload);
                            }
                        }
                        (FRAME_CTRL, Some(&CMD_IDENT)) => {
                            let _ = ident_sender.send(payload[1..].to_vec());
                        }
                        (FRAME_CTRL, Some(&CMD_LINK_STATE)) => {
                            tracing::info!(
                                stations = payload.get(1).copied().unwrap_or(0),
                                "MOOSE30 hotspot stations changed"
                            );
                        }
                        _ => {}
                    }
                });
            }
        }
    })?;

    // Handshake: repeat HELLO until IDENT arrives (the adapter may be booting).
    let started = Instant::now();
    let ident = loop {
        if started.elapsed() >= HANDSHAKE_TIMEOUT || session.stop.load(Ordering::Acquire) {
            return Err("no IDENT reply to HELLO".to_owned());
        }
        session.queue.push_high(frame(FRAME_CTRL, &[CMD_HELLO]));
        match ident_receiver.recv_timeout(HELLO_INTERVAL) {
            Ok(body) => break ident::parse(&body)?,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err("the serial reader stopped during the handshake".to_owned());
            }
        }
    };
    session
        .last_rx_ms
        .store(session.ms_since_epoch(), Ordering::Relaxed);

    // Virtual network port with the adapter's hotspot MAC: frames the Car Thing
    // sends then look like they come from the hotspot itself.
    let device = Arc::new(create_tap(&config.interface, &ident.mac)?);
    *session.tap.write().unwrap_or_else(PoisonError::into_inner) = Some(Arc::clone(&device));
    session.spawn("prelude-m30-tap", {
        let queue = Arc::clone(&session.queue);
        let stop = Arc::clone(&session.stop);
        move || {
            let mut buffer = vec![0_u8; usize::from(u16::MAX)];
            while !stop.load(Ordering::Acquire) {
                match device.recv_timeout(&mut buffer, Duration::from_millis(200)) {
                    Ok(length) if (1..=MAX_PAYLOAD).contains(&length) => {
                        queue.push_network(frame(FRAME_NET, &buffer[..length]));
                    }
                    Ok(_) => {}
                    Err(error) if error.kind() == io::ErrorKind::TimedOut => {}
                    Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                    Err(error) => {
                        tracing::warn!(%error, "reading the MOOSE30 network port failed");
                        stop.store(true, Ordering::Release);
                        break;
                    }
                }
            }
        }
    })?;

    session.spawn("prelude-m30-hb", {
        let queue = Arc::clone(&session.queue);
        let stop = Arc::clone(&session.stop);
        move || {
            while !stop.load(Ordering::Acquire) {
                queue.push_high(frame(FRAME_HEARTBEAT, &[]));
                thread::sleep(HEARTBEAT_INTERVAL);
            }
        }
    })?;

    if config.audio {
        session.spawn("prelude-m30-audio", {
            let queue = Arc::clone(&session.queue);
            let stop = Arc::clone(&session.stop);
            let child = Arc::clone(&session.audio_child);
            let capture = config.capture_device.clone();
            move || pump_audio(&capture, &queue, &stop, &child)
        })?;
    }

    tracing::info!(
        tty = %candidate.tty.display(),
        interface = config.interface,
        ssid = ident.ssid,
        channel = ident.channel,
        firmware = ident.firmware,
        "MOOSE30 adapter linked"
    );
    publish(
        shared,
        Some(LinkInfo {
            interface: config.interface.clone(),
            tty: candidate.tty.clone(),
            ident,
            generation: GENERATION.fetch_add(1, Ordering::Relaxed) + 1,
        }),
    );

    while !session.stop.load(Ordering::Acquire)
        && session.since_last_rx() < LINK_TIMEOUT
        && candidate.tty.exists()
    {
        thread::sleep(MONITOR_INTERVAL);
    }
    tracing::info!(
        dropped_network_frames = session.queue.dropped(),
        "MOOSE30 adapter stopped answering"
    );
    publish(shared, None);
    session.shutdown();
    Ok(())
}

fn baud_rate(baud: u32) -> Result<BaudRate, String> {
    Ok(match baud {
        115_200 => BaudRate::B115200,
        230_400 => BaudRate::B230400,
        460_800 => BaudRate::B460800,
        921_600 => BaudRate::B921600,
        1_000_000 => BaudRate::B1000000,
        1_500_000 => BaudRate::B1500000,
        2_000_000 => BaudRate::B2000000,
        3_000_000 => BaudRate::B3000000,
        other => return Err(format!("unsupported baud rate {other}")),
    })
}

/// Opens the adapter's serial port raw at `baud`. DTR and RTS are left as the
/// kernel sets them on open (both asserted): they drive the Atom Lite's
/// auto-reset circuit, which resets the ESP32 when the two lines differ.
fn open_port(path: &Path, baud: u32) -> Result<File, String> {
    let context = |what: &str, error: &dyn std::fmt::Display| {
        format!("{what} {} failed: {error}", path.display())
    };
    // O_NONBLOCK so open() cannot hang waiting for a carrier signal; cleared below.
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags((OFlag::O_NOCTTY | OFlag::O_NONBLOCK).bits())
        .open(path)
        .map_err(|error| context("opening", &error))?;
    let mut settings = termios::tcgetattr(&file).map_err(|error| context("reading", &error))?;
    termios::cfmakeraw(&mut settings);
    settings
        .control_flags
        .insert(ControlFlags::CLOCAL | ControlFlags::CREAD);
    termios::cfsetspeed(&mut settings, baud_rate(baud)?)
        .map_err(|error| context("setting the speed of", &error))?;
    // Reads return after 100 ms with whatever arrived (possibly nothing).
    settings.control_chars[SpecialCharacterIndices::VMIN as usize] = 0;
    settings.control_chars[SpecialCharacterIndices::VTIME as usize] = 1;
    termios::tcsetattr(&file, SetArg::TCSANOW, &settings)
        .map_err(|error| context("configuring", &error))?;
    fcntl(&file, FcntlArg::F_SETFL(OFlag::empty()))
        .map_err(|error| context("making blocking", &error))?;
    // Drop the ESP32 boot banner and anything else queued before we arrived.
    termios::tcflush(&file, FlushArg::TCIOFLUSH).map_err(|error| context("flushing", &error))?;
    set_low_latency(path);
    Ok(file)
}

/// FTDI chips hold received bytes for up to 16 ms before sending them to the
/// host. One millisecond keeps the echo round trip and heartbeat timing tight.
/// Best effort: other USB-serial chips have no such setting.
fn set_low_latency(path: &Path) {
    let Ok(real) = std::fs::canonicalize(path) else {
        return;
    };
    let Some(name) = real.file_name().and_then(|name| name.to_str()) else {
        return;
    };
    let knob = format!("/sys/class/tty/{name}/device/latency_timer");
    match std::fs::write(&knob, "1") {
        Ok(()) => tracing::info!("set {knob} to 1 ms"),
        Err(error) => tracing::debug!("could not set {knob}: {error}"),
    }
}

fn ip_binary() -> Result<&'static str, String> {
    ["/sbin/ip", "/usr/sbin/ip", "/usr/bin/ip", "/bin/ip"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .ok_or_else(|| "the ip utility is unavailable".to_owned())
}

fn run_ip(arguments: &[&str]) -> Result<(), String> {
    let status = Command::new(ip_binary()?)
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map_err(|error| format!("running ip {arguments:?} failed: {error}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("ip {arguments:?} exited with {status}"))
    }
}

fn create_tap(name: &str, mac: &str) -> Result<tun::Device, String> {
    let mut configuration = tun::Configuration::default();
    configuration
        .tun_name(name)
        .layer(tun::Layer::L2)
        .mtu(1_500)
        .platform_config(|platform| {
            platform.ensure_root_privileges(false);
        });
    let device = tun::create(&configuration)
        .map_err(|error| format!("creating the {name} network port failed: {error}"))?;
    // The link is still down here, so the MAC can change. The access point code
    // brings it up when it starts dnsmasq on it.
    run_ip(&["link", "set", "dev", name, "address", mac])?;
    Ok(device)
}

/// Reads CarPlay audio from the ALSA loopback, encodes it and queues it for the
/// adapter's aux output. Silence is not sent (after a short hold), so an idle
/// car does not keep the serial link busy.
fn pump_audio(
    capture: &str,
    queue: &TxQueue,
    stop: &AtomicBool,
    child_slot: &Mutex<Option<Child>>,
) {
    while !stop.load(Ordering::Acquire) {
        if !loopback_present() {
            tracing::debug!("waiting for the ALSA loopback (snd-aloop) for MOOSE30 audio");
            thread::sleep(Duration::from_secs(2));
            continue;
        }
        let spawned = Command::new("arecord")
            .args([
                "-q",
                "-D",
                capture,
                "-f",
                "S16_LE",
                "-r",
                AUDIO_SAMPLE_RATE,
                "-c",
                "2",
                "-t",
                "raw",
                "--buffer-time=100000",
                "--period-time=10000",
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match spawned {
            Ok(child) => child,
            Err(error) => {
                tracing::warn!(%error, "starting arecord for MOOSE30 audio failed");
                thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        let Some(mut stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            continue;
        };
        *child_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(child);

        let mut raw = [0_u8; AUDIO_CHUNK_BYTES];
        let mut pcm = [0_i16; AUDIO_CHUNK_BYTES / 2];
        let (mut left, mut right) = (adpcm::AdpcmState::default(), adpcm::AdpcmState::default());
        let mut last_sound: Option<Instant> = None;
        while !stop.load(Ordering::Acquire) {
            if stdout.read_exact(&mut raw).is_err() {
                break;
            }
            for (sample, bytes) in pcm.iter_mut().zip(raw.chunks_exact(2)) {
                *sample = i16::from_le_bytes([bytes[0], bytes[1]]);
            }
            if pcm.iter().any(|&sample| sample != 0) {
                last_sound = Some(Instant::now());
            } else if last_sound.is_none_or(|when| when.elapsed() > SILENCE_HOLD) {
                left = adpcm::AdpcmState::default();
                right = adpcm::AdpcmState::default();
                continue;
            }
            let chunk = adpcm::encode_chunk(&mut left, &mut right, &pcm, adpcm::RATE_48000);
            queue.push_high(frame(FRAME_AUDIO, &chunk));
        }
        if let Some(mut child) = child_slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = child.kill();
            let _ = child.wait();
        }
        if !stop.load(Ordering::Acquire) {
            tracing::warn!("arecord stopped; restarting MOOSE30 audio");
            thread::sleep(Duration::from_secs(1));
        }
    }
}
