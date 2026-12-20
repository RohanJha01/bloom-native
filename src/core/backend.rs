//! Native backend coordinator reusing Bloom's existing Win32/WinRT/WMI/WASAPI
//! modules (`battery`, `bluetooth`, `jack`, `system`, `usb`, `wifi`, `types`)
//! with zero Tauri coupling and idle-safe sleeping on every worker.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicIsize, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{w, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoSetProxyBlanket, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
    COINIT_APARTMENTTHREADED, COINIT_MULTITHREADED, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
    RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, EnumWindows, GetClassNameW, GetForegroundWindow, GetMessageW, GetWindowRect,
    IsIconic, IsWindowVisible, IsZoomed, PostMessageW, PostThreadMessageW, SetWindowsHookExW,
    UnhookWindowsHookEx, HHOOK, MSG, MSLLHOOKSTRUCT, WH_MOUSE_LL, WM_APP, WM_LBUTTONDOWN,
    WM_MOUSEMOVE, WM_QUIT, WM_RBUTTONDOWN,
};

use crate::core::agents::{
    run_agent_http_server, wake_agent_http_server, AgentAlertEvent, AgentKind, AgentState,
    AGENT_HOOK_PORT,
};
use crate::core::weather::{fetch_weather, search_cities, CityResult, WeatherData};
use crate::platform::battery::{details_sync, BatteryDetails, ComGuard};
use crate::platform::bluetooth::{
    list_sync as bt_list_sync, set_connected_sync as bt_set_connected_sync,
    unpair_sync as bt_unpair_sync, BtDevice,
};
use crate::platform::jack::{jack_list_devices, WiredAudioConnection};
use crate::platform::system::{sample_metrics, SystemSnapshot};
use crate::platform::types::{WifiStatus, WmiMonitorBrightness, WmiMonitorBrightnessEvent};
use crate::platform::usb::{usb_list_devices, UsbConnection};
use crate::platform::wifi::{
    connect_sync as wifi_connect_sync, connected_ssid, disconnect_sync as wifi_disconnect_sync,
    forget_sync as wifi_forget_sync, list_sync as wifi_list_sync, scan_sync as wifi_scan_sync,
    WifiNetworkList,
};

pub const WM_APP_BACKEND_EVENT: u32 = WM_APP + 1;

#[derive(Clone, Debug, Default)]
pub struct MediaSnapshot {
    pub title: String,
    pub artist: String,
    pub is_playing: bool,
    pub has_media: bool,
    pub position_ms: i64,
    pub duration_ms: i64,
    pub seek_enabled: bool,
    /// Decoded RGBA8 thumbnail `(width, height, pixels)`, uploaded once per track change.
    pub artwork_rgba: Option<(u32, u32, Vec<u8>)>,
}

impl PartialEq for MediaSnapshot {
    fn eq(&self, other: &Self) -> bool {
        self.title == other.title
            && self.artist == other.artist
            && self.is_playing == other.is_playing
            && self.has_media == other.has_media
            && (self.position_ms - other.position_ms).abs() < 1000
            && self.duration_ms == other.duration_ms
            && self.seek_enabled == other.seek_enabled
    }
}

#[derive(Clone, Debug)]
pub enum BackendEvent {
    Battery(BatteryDetails),
    System(SystemSnapshot),
    Wifi(WifiStatus),
    WifiList(WifiNetworkList),
    WifiActionResult {
        ssid: String,
        error: Option<String>,
    },
    Bluetooth(bool),
    BtList(Vec<BtDevice>),
    BtActionResult {
        id: String,
        error: Option<String>,
    },
    WiredDevices {
        usb: Vec<UsbConnection>,
        jack: Vec<WiredAudioConnection>,
    },
    BatterySaver(bool),
    Volume {
        volume: f32,
        is_muted: bool,
    },
    Brightness(u32),
    Media(MediaSnapshot),
    Visualizer([f32; 5]),
    Weather(WeatherData),
    CitySearchResults(Vec<CityResult>),
    NotchOverlap {
        overlapped: bool,
        fullscreen: bool,
        corner_left_covered: bool,
        corner_right_covered: bool,
        any_app_visible: bool,
    },
    EdgeHover(bool),
    HudEdgeHover {
        left: bool,
        right: bool,
    },
    SettingsFileChanged,
    AgentAlert(AgentAlertEvent),
    OutsideClick,
}

#[derive(Clone, Debug)]
pub enum BackendCommand {
    SetVolume(f32),
    ToggleMute,
    SetBrightness(u32),
    SetWifi(bool),
    WifiRefresh,
    WifiScan,
    WifiConnect {
        ssid: String,
        password: Option<String>,
    },
    WifiDisconnect,
    WifiForget(String),
    SetBluetooth(bool),
    BtRefresh,
    BtSetConnected {
        id: String,
        connected: bool,
    },
    BtUnpair(String),
    DevicesRefresh,
    MediaPlayPause,
    MediaNext,
    MediaPrevious,
    MediaSeek(i64),
    OpenSettingsUri(&'static str),
    OpenFolder(PathBuf),
    OpenNotificationCenter,
    OpenSystemTray,
    RefreshNow,
    RefreshWeather {
        lat: Option<f64>,
        lon: Option<f64>,
        city: Option<String>,
    },
    SearchCities(String),
    SampleMetricsOnce,
    SetSystemPolling(bool),
    SetExpanded(bool),
    SimulateAgentAlert(AgentKind),
    Shutdown,
}

static HOOK_TARGET_HWND: AtomicIsize = AtomicIsize::new(0);
static HOOK_HOTZONE_LEFT: AtomicI32 = AtomicI32::new(0);
static HOOK_HOTZONE_RIGHT: AtomicI32 = AtomicI32::new(0);
static HOOK_HOTZONE_TOP: AtomicI32 = AtomicI32::new(0);
static HOOK_HOTZONE_BOTTOM: AtomicI32 = AtomicI32::new(8);
static HOOK_ISLAND_EXPANDED: AtomicBool = AtomicBool::new(false);
static HOOK_ISLAND_L: AtomicI32 = AtomicI32::new(0);
static HOOK_ISLAND_T: AtomicI32 = AtomicI32::new(0);
static HOOK_ISLAND_R: AtomicI32 = AtomicI32::new(0);
static HOOK_ISLAND_B: AtomicI32 = AtomicI32::new(0);
static HOOK_LAST_EDGE_HOVER: AtomicBool = AtomicBool::new(false);
static HOOK_MON_LEFT: AtomicI32 = AtomicI32::new(0);
static HOOK_MON_RIGHT: AtomicI32 = AtomicI32::new(1920);
static HOOK_HUD_TOP: AtomicI32 = AtomicI32::new(410);
static HOOK_HUD_BOTTOM: AtomicI32 = AtomicI32::new(670);
static HOOK_LAST_HUD_LEFT: AtomicBool = AtomicBool::new(false);
static HOOK_LAST_HUD_RIGHT: AtomicBool = AtomicBool::new(false);
static HOOK_HANDLE: AtomicIsize = AtomicIsize::new(0);

static HOOK_EVENT_TX: Mutex<Option<Sender<BackendEvent>>> = Mutex::new(None);
static LAST_BRIGHTNESS_WRITE_MS: AtomicI64 = AtomicI64::new(0);

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[derive(Clone)]
struct EventSink {
    hwnd: isize,
    tx: Sender<BackendEvent>,
}

impl EventSink {
    fn emit(&self, event: BackendEvent) {
        if self.tx.send(event).is_ok() {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(self.hwnd as *mut _)),
                    WM_APP_BACKEND_EVENT,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }
}

pub struct BackendHandle {
    event_rx: Receiver<BackendEvent>,
    media_tx: Sender<BackendCommand>,
    status_tx: Sender<BackendCommand>,
    brightness_tx: Sender<u32>,
    expanded: Arc<AtomicBool>,
    system_polling: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    playing_cv: Arc<(Mutex<bool>, Condvar)>,
    hook_thread_id: AtomicU32,
    threads: Vec<JoinHandle<()>>,
}

impl BackendHandle {
    pub fn start(hwnd: HWND, primary_mon: RECT) -> Self {
        let hwnd_raw = hwnd.0 as isize;
        let (event_tx, event_rx) = channel::<BackendEvent>();
        let (media_tx, media_rx) = channel::<BackendCommand>();
        let (status_tx, status_rx) = channel::<BackendCommand>();
        let (brightness_tx, brightness_rx) = channel::<u32>();

        let shutdown = Arc::new(AtomicBool::new(false));
        let expanded = Arc::new(AtomicBool::new(false));
        let system_polling = Arc::new(AtomicBool::new(false));
        let playing_cv = Arc::new((Mutex::new(false), Condvar::new()));

        let sink = EventSink {
            hwnd: hwnd_raw,
            tx: event_tx.clone(),
        };

        HOOK_TARGET_HWND.store(hwnd_raw, Ordering::Relaxed);
        HOOK_LAST_EDGE_HOVER.store(false, Ordering::Relaxed);
        let mon_cy = (primary_mon.top + primary_mon.bottom) / 2;
        HOOK_MON_LEFT.store(primary_mon.left, Ordering::Relaxed);
        HOOK_MON_RIGHT.store(primary_mon.right, Ordering::Relaxed);
        HOOK_HUD_TOP.store(mon_cy - 130, Ordering::Relaxed);
        HOOK_HUD_BOTTOM.store(mon_cy + 130, Ordering::Relaxed);
        HOOK_LAST_HUD_LEFT.store(false, Ordering::Relaxed);
        HOOK_LAST_HUD_RIGHT.store(false, Ordering::Relaxed);
        if let Ok(mut guard) = HOOK_EVENT_TX.lock() {
            *guard = Some(event_tx);
        }

        let mut threads = Vec::new();
        {
            let s = sink.clone();
            let sd = Arc::clone(&shutdown);
            let pcv = Arc::clone(&playing_cv);
            threads.push(std::thread::spawn(move || {
                media_volume_worker(s, media_rx, sd, pcv);
            }));
        }
        {
            let s = sink.clone();
            let sd = Arc::clone(&shutdown);
            let pcv = Arc::clone(&playing_cv);
            threads.push(std::thread::spawn(move || {
                visualizer_worker(s, sd, pcv);
            }));
        }
        {
            let sd = Arc::clone(&shutdown);
            threads.push(std::thread::spawn(move || {
                brightness_writer_worker(brightness_rx, sd);
            }));
        }
        {
            let s = sink.clone();
            let sd = Arc::clone(&shutdown);
            threads.push(std::thread::spawn(move || {
                brightness_reader_worker(s, sd);
            }));
        }
        {
            let s = sink.clone();
            let sd = Arc::clone(&shutdown);
            let exp = Arc::clone(&expanded);
            let sp = Arc::clone(&system_polling);
            threads.push(std::thread::spawn(move || {
                status_metrics_worker(s, status_rx, sd, exp, sp);
            }));
        }
        {
            let s = sink.clone();
            let sd = Arc::clone(&shutdown);
            threads.push(std::thread::spawn(move || {
                overlap_monitor_worker(s, sd, hwnd_raw, primary_mon);
            }));
        }
        {
            let s = sink.clone();
            let sd = Arc::clone(&shutdown);
            threads.push(std::thread::spawn(move || {
                run_agent_http_server(
                    AGENT_HOOK_PORT,
                    move |ev| s.emit(BackendEvent::AgentAlert(ev)),
                    sd,
                );
            }));
        }

        let hook_tid = Arc::new(AtomicU32::new(0));
        let hook_tid_clone = Arc::clone(&hook_tid);
        {
            let sd = Arc::clone(&shutdown);
            threads.push(std::thread::spawn(move || {
                mouse_hook_worker(hook_tid_clone, sd);
            }));
        }
        for _ in 0..20 {
            if hook_tid.load(Ordering::Relaxed) != 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }

        Self {
            event_rx,
            media_tx,
            status_tx,
            brightness_tx,
            expanded,
            system_polling,
            shutdown,
            playing_cv,
            hook_thread_id: AtomicU32::new(hook_tid.load(Ordering::Relaxed)),
            threads,
        }
    }

    pub fn try_recv(&self) -> Option<BackendEvent> {
        self.event_rx.try_recv().ok()
    }

    pub fn send(&mut self, cmd: BackendCommand) {
        match cmd {
            BackendCommand::SetVolume(_)
            | BackendCommand::ToggleMute
            | BackendCommand::MediaPlayPause
            | BackendCommand::MediaNext
            | BackendCommand::MediaPrevious
            | BackendCommand::MediaSeek(_) => {
                let _ = self.media_tx.send(cmd);
            }
            BackendCommand::SetBrightness(val) => {
                let clamped = val.min(100);
                LAST_BRIGHTNESS_WRITE_MS.store(now_ms(), Ordering::Relaxed);
                let _ = self.brightness_tx.send(clamped);
            }
            BackendCommand::SetExpanded(exp) => {
                self.expanded.store(exp, Ordering::Relaxed);
                HOOK_ISLAND_EXPANDED.store(exp, Ordering::Relaxed);
                let _ = self.status_tx.send(BackendCommand::SetExpanded(exp));
            }
            BackendCommand::SetSystemPolling(poll) => {
                self.system_polling.store(poll, Ordering::Relaxed);
                if poll {
                    let _ = self.status_tx.send(BackendCommand::SetSystemPolling(true));
                }
            }
            BackendCommand::Shutdown => self.shutdown(),
            other => {
                let _ = self.status_tx.send(other);
            }
        }
    }

    pub fn update_hook_geometry(&self, hotzone: (i32, i32, i32, i32), island_screen: RECT) {
        HOOK_HOTZONE_LEFT.store(hotzone.0, Ordering::Relaxed);
        HOOK_HOTZONE_TOP.store(hotzone.1, Ordering::Relaxed);
        HOOK_HOTZONE_RIGHT.store(hotzone.2, Ordering::Relaxed);
        HOOK_HOTZONE_BOTTOM.store(hotzone.3, Ordering::Relaxed);
        HOOK_ISLAND_L.store(island_screen.left, Ordering::Relaxed);
        HOOK_ISLAND_T.store(island_screen.top, Ordering::Relaxed);
        HOOK_ISLAND_R.store(island_screen.right, Ordering::Relaxed);
        HOOK_ISLAND_B.store(island_screen.bottom, Ordering::Relaxed);
    }

    pub fn shutdown(&mut self) {
        if self.shutdown.swap(true, Ordering::Relaxed) {
            return;
        }
        let (lock, cv) = &*self.playing_cv;
        if let Ok(mut playing) = lock.lock() {
            *playing = false;
            cv.notify_all();
        }
        let _ = self.media_tx.send(BackendCommand::Shutdown);
        let _ = self.status_tx.send(BackendCommand::Shutdown);
        wake_agent_http_server(AGENT_HOOK_PORT);
        let tid = self.hook_thread_id.load(Ordering::Relaxed);
        if tid != 0 {
            unsafe {
                let _ = PostThreadMessageW(tid, WM_QUIT, WPARAM(0), LPARAM(0));
            }
        }
        if let Ok(mut guard) = HOOK_EVENT_TX.lock() {
            *guard = None;
        }
        let _ = self.threads.drain(..);
    }
}

impl Drop for BackendHandle {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn set_playing_state(pcv: &(Mutex<bool>, Condvar), playing: bool) {
    let (lock, cv) = pcv;
    if let Ok(mut guard) = lock.lock() {
        if *guard != playing {
            *guard = playing;
            cv.notify_all();
        }
    }
}

fn decode_thumbnail_rgba(
    props: &windows::Media::Control::GlobalSystemMediaTransportControlsSessionMediaProperties,
) -> Option<(u32, u32, Vec<u8>)> {
    use windows::Storage::Streams::DataReader;
    let stream = props.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
    let reader = DataReader::CreateDataReader(&stream).ok()?;
    let mut all_bytes = Vec::new();
    let chunk_size = 65536u32;
    loop {
        let loaded = reader.LoadAsync(chunk_size).ok()?.join().ok()?;
        if loaded == 0 {
            break;
        }
        let mut chunk = vec![0u8; loaded as usize];
        reader.ReadBytes(&mut chunk).ok()?;
        all_bytes.extend_from_slice(&chunk);
    }
    if all_bytes.is_empty() {
        return None;
    }
    let img = image::load_from_memory(&all_bytes).ok()?;
    let thumb = img.thumbnail(144, 144).to_rgba8();
    let (w, h) = thumb.dimensions();
    Some((w, h, thumb.into_raw()))
}

fn media_volume_worker(
    sink: EventSink,
    rx: Receiver<BackendCommand>,
    shutdown: Arc<AtomicBool>,
    playing_cv: Arc<(Mutex<bool>, Condvar)>,
) {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus,
    };
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{eConsole, eRender, IMMDeviceEnumerator};

    unsafe {
        let _com = ComGuard::new();
        let enumerator = CoCreateInstance::<_, IMMDeviceEnumerator>(
            &windows::Win32::Media::Audio::MMDeviceEnumerator,
            None,
            CLSCTX_ALL,
        )
        .ok();
        let mut device = enumerator
            .as_ref()
            .and_then(|e| e.GetDefaultAudioEndpoint(eRender, eConsole).ok());
        let mut endpoint: Option<IAudioEndpointVolume> = device
            .as_ref()
            .and_then(|d| d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok());
        let mut current_device_id = device
            .as_ref()
            .and_then(|d| d.GetId().ok())
            .map(|id| {
                let s = PCWSTR::from_raw(id.0).to_string().unwrap_or_default();
                CoTaskMemFree(Some(id.0 as *const _));
                s
            })
            .unwrap_or_default();

        let mut manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .and_then(|op| op.join())
            .ok();

        let mut last_vol = -1.0f32;
        let mut last_muted = false;
        let mut last_media: Option<MediaSnapshot> = None;
        let mut cached_art_key: Option<(String, String)> = None;
        let mut cached_art: Option<(u32, u32, Vec<u8>)> = None;
        let mut last_media_check = Instant::now() - Duration::from_secs(5);
        let mut last_device_check = Instant::now();

        while !shutdown.load(Ordering::Relaxed) {
            if last_device_check.elapsed() >= Duration::from_secs(3) {
                last_device_check = Instant::now();
                if let Some(ref enum_ref) = enumerator {
                    if let Ok(new_dev) = enum_ref.GetDefaultAudioEndpoint(eRender, eConsole) {
                        if let Ok(id) = new_dev.GetId() {
                            let new_id = PCWSTR::from_raw(id.0).to_string().unwrap_or_default();
                            CoTaskMemFree(Some(id.0 as *const _));
                            if new_id != current_device_id || endpoint.is_none() {
                                current_device_id = new_id;
                                device = Some(new_dev);
                                endpoint = device.as_ref().and_then(|d| {
                                    d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None).ok()
                                });
                                last_vol = -1.0;
                            }
                        }
                    }
                }
            }

            if let Ok(cmd) = rx.recv_timeout(Duration::from_millis(250)) {
                match cmd {
                    BackendCommand::Shutdown => break,
                    BackendCommand::SetVolume(vol) => {
                        if let Some(ref aev) = endpoint {
                            let v = vol.clamp(0.0, 1.0);
                            let _ = aev.SetMasterVolumeLevelScalar(v, std::ptr::null());
                            if v > 0.0 {
                                let _ = aev.SetMute(false, std::ptr::null());
                            }
                            last_vol = -1.0;
                        }
                    }
                    BackendCommand::ToggleMute => {
                        if let Some(ref aev) = endpoint {
                            let cur = aev.GetMute().map(|m| m.as_bool()).unwrap_or(false);
                            let _ = aev.SetMute(!cur, std::ptr::null());
                            last_vol = -1.0;
                        }
                    }
                    BackendCommand::MediaPlayPause => {
                        if let Some(ref mgr) = manager {
                            if let Ok(session) = mgr.GetCurrentSession() {
                                let _ = session.TryTogglePlayPauseAsync();
                                last_media_check = Instant::now() - Duration::from_secs(5);
                            }
                        }
                    }
                    BackendCommand::MediaNext => {
                        if let Some(ref mgr) = manager {
                            if let Ok(session) = mgr.GetCurrentSession() {
                                let _ = session.TrySkipNextAsync();
                                last_media_check = Instant::now() - Duration::from_secs(5);
                            }
                        }
                    }
                    BackendCommand::MediaPrevious => {
                        if let Some(ref mgr) = manager {
                            if let Ok(session) = mgr.GetCurrentSession() {
                                let _ = session.TrySkipPreviousAsync();
                                last_media_check = Instant::now() - Duration::from_secs(5);
                            }
                        }
                    }
                    BackendCommand::MediaSeek(pos_ms) => {
                        if let Some(ref mgr) = manager {
                            if let Ok(session) = mgr.GetCurrentSession() {
                                let _ = session.TryChangePlaybackPositionAsync(pos_ms * 10_000);
                                last_media_check = Instant::now() - Duration::from_secs(5);
                            }
                        }
                    }
                    _ => {}
                }
            }

            if let Some(ref aev) = endpoint {
                if let (Ok(vol), Ok(muted)) = (aev.GetMasterVolumeLevelScalar(), aev.GetMute()) {
                    let is_muted = muted.as_bool();
                    if (vol - last_vol).abs() > 0.002 || is_muted != last_muted {
                        last_vol = vol;
                        last_muted = is_muted;
                        sink.emit(BackendEvent::Volume {
                            volume: vol,
                            is_muted,
                        });
                    }
                }
            }

            if last_media_check.elapsed() >= Duration::from_millis(1200) {
                last_media_check = Instant::now();
                if manager.is_none() {
                    manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                        .and_then(|op| op.join())
                        .ok();
                }

                let mut best: Option<MediaSnapshot> = None;
                if let Some(ref mgr) = manager {
                    if let Ok(sessions) = mgr.GetSessions() {
                        for i in 0..sessions.Size().unwrap_or(0) {
                            let Ok(session) = sessions.GetAt(i) else {
                                continue;
                            };
                            let is_playing = session
                                .GetPlaybackInfo()
                                .ok()
                                .and_then(|p| p.PlaybackStatus().ok())
                                == Some(
                                    GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing,
                                );
                            let Ok(props) = session
                                .TryGetMediaPropertiesAsync()
                                .and_then(|op| op.join())
                            else {
                                continue;
                            };
                            let title = props.Title().unwrap_or_default().to_string();
                            if title.is_empty() {
                                continue;
                            }
                            let artist = props.Artist().unwrap_or_default().to_string();
                            let key = (title.clone(), artist.clone());
                            if cached_art_key.as_ref() != Some(&key) {
                                cached_art = decode_thumbnail_rgba(&props);
                                cached_art_key = Some(key);
                            }

                            let (position_ms, duration_ms, seek_enabled) = match session
                                .GetTimelineProperties()
                            {
                                Ok(tl) => {
                                    let start =
                                        tl.StartTime().map(|t| t.Duration / 10_000).unwrap_or(0);
                                    let end =
                                        tl.EndTime().map(|t| t.Duration / 10_000).unwrap_or(0);
                                    let pos =
                                        tl.Position().map(|t| t.Duration / 10_000).unwrap_or(0);
                                    let seek = session
                                        .GetPlaybackInfo()
                                        .ok()
                                        .and_then(|pi| pi.Controls().ok())
                                        .map(|c| c.IsPlaybackPositionEnabled().unwrap_or(false))
                                        .unwrap_or(false);
                                    (pos, (end - start).max(0), seek)
                                }
                                Err(_) => (0, 0, false),
                            };

                            let snap = MediaSnapshot {
                                title,
                                artist,
                                is_playing,
                                has_media: true,
                                position_ms,
                                duration_ms,
                                seek_enabled,
                                artwork_rgba: cached_art.clone(),
                            };
                            if is_playing {
                                best = Some(snap);
                                break;
                            }
                            if best.is_none() {
                                best = Some(snap);
                            }
                        }
                    }
                }

                let current = best.unwrap_or_default();
                if last_media.as_ref() != Some(&current) {
                    set_playing_state(&playing_cv, current.is_playing);
                    last_media = Some(current.clone());
                    sink.emit(BackendEvent::Media(current));
                }
            }
        }
    }
}

fn visualizer_worker(
    sink: EventSink,
    shutdown: Arc<AtomicBool>,
    playing_cv: Arc<(Mutex<bool>, Condvar)>,
) {
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IAudioCaptureClient, IAudioClient, IMMDevice, IMMDeviceEnumerator,
        AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK,
    };

    const NUM_BANDS: usize = 5;
    const FFT_SIZE: usize = 512;

    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
        let mut max_band_energies = [0.01f32; NUM_BANDS];
        let mut prev_values = [0.15f32; NUM_BANDS];

        while !shutdown.load(Ordering::Relaxed) {
            {
                let (lock, cv) = &*playing_cv;
                let Ok(mut playing) = lock.lock() else {
                    break;
                };
                while !*playing && !shutdown.load(Ordering::Relaxed) {
                    playing = match cv.wait(playing) {
                        Ok(g) => g,
                        Err(_) => break,
                    };
                }
            }
            if shutdown.load(Ordering::Relaxed) {
                break;
            }

            let _: std::result::Result<(), ()> = (|| {
                let enumerator: IMMDeviceEnumerator = CoCreateInstance(
                    &windows::Win32::Media::Audio::MMDeviceEnumerator,
                    None,
                    CLSCTX_ALL,
                )
                .map_err(|_| ())?;
                let device: IMMDevice = enumerator
                    .GetDefaultAudioEndpoint(eRender, eConsole)
                    .map_err(|_| ())?;
                let audio_client: IAudioClient =
                    device.Activate(CLSCTX_ALL, None).map_err(|_| ())?;
                let format_ptr = audio_client.GetMixFormat().map_err(|_| ())?;
                let channels = (*format_ptr).nChannels as usize;
                let bytes_per_sample = ((*format_ptr).wBitsPerSample / 8) as usize;
                if bytes_per_sample == 0 || channels == 0 || bytes_per_sample > 4 {
                    CoTaskMemFree(Some(format_ptr as *const _));
                    return Err(());
                }
                let init_ok = audio_client
                    .Initialize(
                        AUDCLNT_SHAREMODE_SHARED,
                        AUDCLNT_STREAMFLAGS_LOOPBACK,
                        10_000_000,
                        0,
                        format_ptr,
                        Some(std::ptr::null()),
                    )
                    .is_ok();
                CoTaskMemFree(Some(format_ptr as *const _));
                if !init_ok {
                    return Err(());
                }

                let capture_client: IAudioCaptureClient =
                    audio_client.GetService().map_err(|_| ())?;
                audio_client.Start().map_err(|_| ())?;

                let mut fft_buffer = vec![0.0f32; FFT_SIZE];
                let mut fft_input =
                    vec![rustfft::num_complex::Complex::new(0.0f32, 0.0f32); FFT_SIZE];
                let mut buffer_pos = 0usize;
                let mut planner = rustfft::FftPlanner::<f32>::new();
                let fft = planner.plan_fft_forward(FFT_SIZE);

                while !shutdown.load(Ordering::Relaxed) {
                    let is_playing = playing_cv.0.lock().map(|g| *g).unwrap_or(false);
                    if !is_playing {
                        let _ = audio_client.Stop();
                        let _ = audio_client.Reset();
                        return Ok(());
                    }

                    std::thread::sleep(Duration::from_millis(32));

                    let mut invalidated = false;
                    loop {
                        let Ok(packet_len) = capture_client.GetNextPacketSize() else {
                            invalidated = true;
                            break;
                        };
                        if packet_len == 0 {
                            break;
                        }
                        let mut data_ptr: *mut u8 = std::ptr::null_mut();
                        let mut num_frames = 0u32;
                        let mut flags = 0u32;
                        if capture_client
                            .GetBuffer(&mut data_ptr, &mut num_frames, &mut flags, None, None)
                            .is_err()
                        {
                            invalidated = true;
                            break;
                        }

                        if !data_ptr.is_null() && num_frames > 0 {
                            let stride = channels * bytes_per_sample;
                            for frame in 0..num_frames as usize {
                                let base = frame * stride;
                                let mut sample_val = 0i64;
                                for ch in 0..channels {
                                    let off = base + ch * bytes_per_sample;
                                    let s = match bytes_per_sample {
                                        2 => *(data_ptr.add(off) as *const i16) as i64,
                                        4 => *(data_ptr.add(off) as *const i32) as i64,
                                        _ => 0,
                                    };
                                    sample_val = sample_val.wrapping_add(s);
                                }
                                sample_val /= channels as i64;
                                let norm = match bytes_per_sample {
                                    2 => sample_val as f32 / 32768.0,
                                    4 => sample_val as f32 / 2147483648.0,
                                    _ => 0.0,
                                };
                                if buffer_pos < FFT_SIZE {
                                    let w = 0.5
                                        * (1.0
                                            - (2.0 * std::f32::consts::PI * buffer_pos as f32
                                                / FFT_SIZE as f32)
                                                .cos());
                                    fft_buffer[buffer_pos] = norm * w;
                                    buffer_pos += 1;
                                }
                                if buffer_pos >= FFT_SIZE {
                                    for (i, &sample) in fft_buffer.iter().enumerate() {
                                        fft_input[i] =
                                            rustfft::num_complex::Complex::new(sample, 0.0);
                                    }
                                    fft.process(&mut fft_input);
                                    let ranges = [(1, 2), (2, 6), (6, 18), (18, 60), (60, 200)];
                                    let weighting = [1.2f32, 1.2, 1.5, 2.8, 5.0];
                                    let mut out = [0.0f32; NUM_BANDS];
                                    for (idx, &(b0, b1)) in ranges.iter().enumerate() {
                                        let mut sum = 0.0f32;
                                        let mut count = 0u32;
                                        for bin in
                                            fft_input.iter().take(b1.min(FFT_SIZE / 2)).skip(b0)
                                        {
                                            sum += bin.norm();
                                            count += 1;
                                        }
                                        let mag = (sum / count.max(1) as f32) * weighting[idx];
                                        if mag > max_band_energies[idx] {
                                            max_band_energies[idx] = mag;
                                        } else {
                                            max_band_energies[idx] *= 0.99;
                                        }
                                        let target = (mag / max_band_energies[idx].max(0.12))
                                            .min(1.0)
                                            .powf(0.75);
                                        let smooth = if target > prev_values[idx] {
                                            0.12
                                        } else {
                                            0.22
                                        };
                                        out[idx] = (prev_values[idx] * smooth
                                            + target * (1.0 - smooth))
                                            .clamp(0.18, 1.0);
                                        prev_values[idx] = out[idx];
                                    }
                                    sink.emit(BackendEvent::Visualizer(out));
                                    buffer_pos = 0;
                                }
                            }
                            let _ = capture_client.ReleaseBuffer(num_frames);
                        }
                    }

                    if invalidated {
                        let _ = audio_client.Stop();
                        return Err(());
                    }
                }
                let _ = audio_client.Stop();
                Ok(())
            })();

            if !shutdown.load(Ordering::Relaxed) {
                let is_playing = playing_cv.0.lock().map(|g| *g).unwrap_or(false);
                if is_playing {
                    std::thread::sleep(Duration::from_millis(1500));
                }
            }
        }

        if com_ok {
            CoUninitialize();
        }
    }
}

fn brightness_writer_worker(rx: Receiver<u32>, shutdown: Arc<AtomicBool>) {
    use windows::Win32::System::Variant::{VariantClear, VARENUM, VARIANT};
    use windows::Win32::System::Wmi::{
        IWbemClassObject, IWbemLocator, WbemLocator, WBEM_GENERIC_FLAG_TYPE,
    };

    unsafe {
        let com_ok = CoInitializeEx(None, COINIT_MULTITHREADED).is_ok();
        let locator: IWbemLocator = match CoCreateInstance(&WbemLocator, None, CLSCTX_ALL) {
            Ok(l) => l,
            Err(_) => {
                if com_ok {
                    CoUninitialize();
                }
                return;
            }
        };
        let ns = windows::core::BSTR::from("root\\WMI");
        let empty = windows::core::BSTR::new();
        let Ok(services) = locator.ConnectServer(&ns, &empty, &empty, &empty, 0, &empty, None)
        else {
            if com_ok {
                CoUninitialize();
            }
            return;
        };
        let _ = CoSetProxyBlanket(
            &services,
            10,
            0,
            PCWSTR::null(),
            RPC_C_AUTHN_LEVEL_CALL,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
        );
        let in_cls = {
            let mut class_def: Option<IWbemClassObject> = None;
            let mut params: Option<IWbemClassObject> = None;
            if services
                .GetObject(
                    &windows::core::BSTR::from("WmiMonitorBrightnessMethods"),
                    WBEM_GENERIC_FLAG_TYPE(0),
                    None,
                    Some(&mut class_def),
                    None,
                )
                .is_ok()
            {
                if let Some(ref c) = class_def {
                    let _ =
                        c.GetMethod(w!("WmiSetBrightness"), 0, &mut params, std::ptr::null_mut());
                }
            }
            params
        };

        while let Ok(mut brightness) = rx.recv() {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
            while let Ok(newer) = rx.try_recv() {
                brightness = newer;
            }
            let brightness = brightness.min(100);
            let wql = windows::core::BSTR::from("WQL");
            let q = windows::core::BSTR::from("SELECT * FROM WmiMonitorBrightnessMethods");
            if let Ok(enum_obj) = services.ExecQuery(&wql, &q, WBEM_GENERIC_FLAG_TYPE(0), None) {
                let mut row = [None::<IWbemClassObject>; 1];
                let mut returned = 0u32;
                while enum_obj.Next(-1, &mut row, &mut returned).is_ok() && returned > 0 {
                    let Some(obj) = row[0].take() else {
                        continue;
                    };
                    let mut var = VARIANT::default();
                    if obj.Get(w!("__RELPATH"), 0, &mut var, None, None).is_ok() {
                        let relpath = var.Anonymous.Anonymous.Anonymous.bstrVal.to_string();
                        let _ = VariantClear(&mut var);
                        if !relpath.is_empty() {
                            if let Some(ref params_cls) = in_cls {
                                if let Ok(in_params) = params_cls.SpawnInstance(0) {
                                    let mut b_var = VARIANT::default();
                                    let b_anon = &mut b_var.Anonymous.Anonymous;
                                    b_anon.vt = VARENUM(17);
                                    b_anon.Anonymous.bVal = brightness as u8;
                                    let _ = in_params.Put(w!("Brightness"), 0, &b_var, 0);

                                    let mut t_var = VARIANT::default();
                                    let t_anon = &mut t_var.Anonymous.Anonymous;
                                    t_anon.vt = VARENUM(3);
                                    t_anon.Anonymous.lVal = 0;
                                    let _ = in_params.Put(w!("Timeout"), 0, &t_var, 0);

                                    let _ = services.ExecMethod(
                                        &windows::core::BSTR::from(relpath.as_str()),
                                        &windows::core::BSTR::from("WmiSetBrightness"),
                                        WBEM_GENERIC_FLAG_TYPE(0),
                                        None,
                                        Some(&in_params),
                                        None,
                                        None,
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
        if com_ok {
            CoUninitialize();
        }
    }
}

fn brightness_reader_worker(sink: EventSink, shutdown: Arc<AtomicBool>) {
    let Ok(com_lib) = wmi::COMLibrary::new() else {
        return;
    };
    let Ok(wmi_con) = wmi::WMIConnection::with_namespace_path("root\\WMI", com_lib) else {
        return;
    };
    let mut last_brightness = wmi_con
        .query::<WmiMonitorBrightness>()
        .ok()
        .and_then(|res| res.first().map(|b| u32::from(b.current_brightness)))
        .unwrap_or(50);
    sink.emit(BackendEvent::Brightness(last_brightness));

    if let Ok(events) = wmi_con
        .raw_notification::<WmiMonitorBrightnessEvent>("SELECT * FROM WmiMonitorBrightnessEvent")
    {
        for event in events {
            if shutdown.load(Ordering::Relaxed) {
                return;
            }
            let Ok(event) = event else {
                break;
            };
            let brightness = u32::from(event.brightness);
            if now_ms() - LAST_BRIGHTNESS_WRITE_MS.load(Ordering::Relaxed) < 1500
                || brightness == last_brightness
            {
                continue;
            }
            last_brightness = brightness;
            sink.emit(BackendEvent::Brightness(brightness));
        }
    };
}

fn status_metrics_worker(
    sink: EventSink,
    rx: Receiver<BackendCommand>,
    shutdown: Arc<AtomicBool>,
    expanded: Arc<AtomicBool>,
    system_polling: Arc<AtomicBool>,
) {
    use windows::Devices::Radios::RadioKind;
    use windows::System::Power::{EnergySaverStatus, PowerManager};

    let _com = ComGuard::new();

    let push_status = || {
        sink.emit(BackendEvent::Battery(details_sync()));
        let wifi_on = get_radio_state_sync(RadioKind::WiFi).unwrap_or(false);
        let ssid = if wifi_on { connected_ssid() } else { None };
        sink.emit(BackendEvent::Wifi(WifiStatus {
            enabled: wifi_on,
            connected: ssid.is_some(),
            ssid,
        }));
        let bt_on = get_radio_state_sync(RadioKind::Bluetooth).unwrap_or(false);
        sink.emit(BackendEvent::Bluetooth(bt_on));
        let saver_on = PowerManager::EnergySaverStatus()
            .map(|s| s == EnergySaverStatus::On)
            .unwrap_or(false);
        sink.emit(BackendEvent::BatterySaver(saver_on));
    };

    let push_metrics = || {
        sink.emit(BackendEvent::System(sample_metrics()));
    };

    push_status();
    push_metrics();
    {
        let s = sink.clone();
        let sd = Arc::clone(&shutdown);
        std::thread::spawn(move || {
            let _com = ComGuard::new();
            std::thread::sleep(Duration::from_millis(350));
            if sd.load(Ordering::Relaxed) {
                return;
            }
            s.emit(BackendEvent::System(sample_metrics()));
            if sd.load(Ordering::Relaxed) {
                return;
            }
            s.emit(BackendEvent::BtList(bt_list_sync()));
            if sd.load(Ordering::Relaxed) {
                return;
            }
            s.emit(BackendEvent::WiredDevices {
                usb: usb_list_devices(),
                jack: jack_list_devices(),
            });
        });
    }
    let mut last_status = Instant::now();
    let mut last_metrics = Instant::now();
    let mut weather_target: Option<(Option<f64>, Option<f64>, Option<String>)> = None;
    let mut last_weather = Instant::now();
    let settings_path = crate::core::settings::BloomSettings::settings_path();
    let mut last_settings_mtime = std::fs::metadata(&settings_path)
        .and_then(|m| m.modified())
        .ok();
    let mut last_settings_check = Instant::now();

    while !shutdown.load(Ordering::Relaxed) {
        let is_exp = expanded.load(Ordering::Relaxed);
        let wait_dur = if is_exp || system_polling.load(Ordering::Relaxed) {
            Duration::from_millis(450)
        } else {
            Duration::from_secs(2)
        };
        if let Ok(cmd) = rx.recv_timeout(wait_dur) {
            match cmd {
                BackendCommand::Shutdown => break,
                BackendCommand::SetWifi(on) => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let _com = ComGuard::new();
                        let _ = set_radio_state_sync(RadioKind::WiFi, on);
                        let ssid = if on { connected_ssid() } else { None };
                        s.emit(BackendEvent::Wifi(WifiStatus {
                            enabled: on,
                            connected: ssid.is_some(),
                            ssid,
                        }));
                        if on {
                            if let Ok(list) = wifi_list_sync() {
                                s.emit(BackendEvent::WifiList(list));
                            }
                        }
                    });
                }
                BackendCommand::WifiRefresh => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let list = wifi_list_sync().unwrap_or(WifiNetworkList {
                            networks: Vec::new(),
                            location_denied: false,
                        });
                        s.emit(BackendEvent::WifiList(list));
                    });
                }
                BackendCommand::WifiScan => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let _ = wifi_scan_sync();
                        std::thread::sleep(Duration::from_millis(1800));
                        if let Ok(list) = wifi_list_sync() {
                            s.emit(BackendEvent::WifiList(list));
                        }
                    });
                }
                BackendCommand::WifiConnect { ssid, password } => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let res = wifi_connect_sync(&ssid, password.as_deref());
                        s.emit(BackendEvent::WifiActionResult {
                            ssid,
                            error: res.err(),
                        });
                        let current_ssid = connected_ssid();
                        s.emit(BackendEvent::Wifi(WifiStatus {
                            enabled: true,
                            connected: current_ssid.is_some(),
                            ssid: current_ssid,
                        }));
                        if let Ok(list) = wifi_list_sync() {
                            s.emit(BackendEvent::WifiList(list));
                        }
                    });
                }
                BackendCommand::WifiDisconnect => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let _ = wifi_disconnect_sync();
                        s.emit(BackendEvent::Wifi(WifiStatus {
                            enabled: true,
                            connected: false,
                            ssid: None,
                        }));
                        if let Ok(list) = wifi_list_sync() {
                            s.emit(BackendEvent::WifiList(list));
                        }
                    });
                }
                BackendCommand::WifiForget(ssid) => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let _ = wifi_forget_sync(&ssid);
                        let current_ssid = connected_ssid();
                        s.emit(BackendEvent::Wifi(WifiStatus {
                            enabled: true,
                            connected: current_ssid.is_some(),
                            ssid: current_ssid,
                        }));
                        if let Ok(list) = wifi_list_sync() {
                            s.emit(BackendEvent::WifiList(list));
                        }
                    });
                }
                BackendCommand::SetBluetooth(on) => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let _com = ComGuard::new();
                        let _ = set_radio_state_sync(RadioKind::Bluetooth, on);
                        s.emit(BackendEvent::Bluetooth(on));
                        if on {
                            s.emit(BackendEvent::BtList(bt_list_sync()));
                        }
                    });
                }
                BackendCommand::BtRefresh => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let _com = ComGuard::new();
                        s.emit(BackendEvent::BtList(bt_list_sync()));
                    });
                }
                BackendCommand::BtSetConnected { id, connected } => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let _com = ComGuard::new();
                        let res = bt_set_connected_sync(&id, connected);
                        s.emit(BackendEvent::BtActionResult {
                            id,
                            error: res.err(),
                        });
                        std::thread::sleep(Duration::from_millis(600));
                        s.emit(BackendEvent::BtList(bt_list_sync()));
                    });
                }
                BackendCommand::BtUnpair(id) => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let _com = ComGuard::new();
                        let res = bt_unpair_sync(&id);
                        s.emit(BackendEvent::BtActionResult {
                            id,
                            error: res.err(),
                        });
                        s.emit(BackendEvent::BtList(bt_list_sync()));
                    });
                }
                BackendCommand::DevicesRefresh => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let _com = ComGuard::new();
                        s.emit(BackendEvent::Battery(details_sync()));
                        s.emit(BackendEvent::BtList(bt_list_sync()));
                        s.emit(BackendEvent::WiredDevices {
                            usb: usb_list_devices(),
                            jack: jack_list_devices(),
                        });
                    });
                }
                BackendCommand::OpenSettingsUri(uri) => {
                    open_uri(uri);
                }
                BackendCommand::OpenFolder(path) => {
                    open_uri(&path.to_string_lossy());
                }
                BackendCommand::OpenNotificationCenter => {
                    send_win_key_combo(0x4E);
                }
                BackendCommand::OpenSystemTray => {
                    send_win_key_combo(0x42);
                    std::thread::sleep(Duration::from_millis(60));
                    send_single_key(0x0D);
                }
                BackendCommand::RefreshWeather { lat, lon, city } => {
                    weather_target = Some((lat, lon, city.clone()));
                    last_weather = Instant::now();
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        if let Ok(data) = fetch_weather(lat, lon, city.as_deref()) {
                            s.emit(BackendEvent::Weather(data));
                        }
                    });
                }
                BackendCommand::SearchCities(query) => {
                    let s = sink.clone();
                    std::thread::spawn(move || {
                        let results = search_cities(&query).unwrap_or_default();
                        s.emit(BackendEvent::CitySearchResults(results));
                    });
                }
                BackendCommand::SampleMetricsOnce => {
                    push_metrics();
                    last_metrics = Instant::now();
                }
                BackendCommand::SimulateAgentAlert(kind) => {
                    let s = sink.clone();
                    let sd = Arc::clone(&shutdown);
                    std::thread::spawn(move || {
                        let session_id = format!("preview-{}", kind.label());
                        s.emit(BackendEvent::AgentAlert(AgentAlertEvent {
                            agent: kind.clone(),
                            state: AgentState::Thinking,
                            session_id: session_id.clone(),
                            title: "bloom".to_string(),
                            message: "Thinking…".to_string(),
                        }));
                        std::thread::sleep(Duration::from_millis(1500));
                        if sd.load(Ordering::Relaxed) {
                            return;
                        }
                        s.emit(BackendEvent::AgentAlert(AgentAlertEvent {
                            agent: kind.clone(),
                            state: AgentState::Working,
                            session_id: session_id.clone(),
                            title: "bloom".to_string(),
                            message: "Editing island_ui.rs…".to_string(),
                        }));
                        std::thread::sleep(Duration::from_millis(1600));
                        if sd.load(Ordering::Relaxed) {
                            return;
                        }
                        s.emit(BackendEvent::AgentAlert(AgentAlertEvent {
                            agent: kind,
                            state: AgentState::Done,
                            session_id,
                            title: "bloom".to_string(),
                            message: "Finished preview".to_string(),
                        }));
                    });
                }
                BackendCommand::RefreshNow
                | BackendCommand::SetExpanded(true)
                | BackendCommand::SetSystemPolling(true) => {
                    push_status();
                    push_metrics();
                    last_status = Instant::now();
                    last_metrics = Instant::now();
                }
                _ => {}
            }
        }

        if shutdown.load(Ordering::Relaxed) {
            break;
        }
        let metrics_interval = if system_polling.load(Ordering::Relaxed) {
            Duration::from_millis(1000)
        } else {
            Duration::from_millis(1800)
        };
        if (expanded.load(Ordering::Relaxed) || system_polling.load(Ordering::Relaxed))
            && last_metrics.elapsed() >= metrics_interval
        {
            push_metrics();
            last_metrics = Instant::now();
        }
        if last_status.elapsed() >= Duration::from_secs(20) {
            push_status();
            last_status = Instant::now();
        }
        if let Some((lat, lon, ref city)) = weather_target {
            if last_weather.elapsed() >= Duration::from_secs(30 * 60) {
                last_weather = Instant::now();
                let s = sink.clone();
                let c = city.clone();
                std::thread::spawn(move || {
                    if let Ok(data) = fetch_weather(lat, lon, c.as_deref()) {
                        s.emit(BackendEvent::Weather(data));
                    }
                });
            }
        }
        if last_settings_check.elapsed() >= Duration::from_secs(2) {
            last_settings_check = Instant::now();
            if let Ok(mtime) = std::fs::metadata(&settings_path).and_then(|m| m.modified()) {
                if last_settings_mtime != Some(mtime) {
                    last_settings_mtime = Some(mtime);
                    if crate::core::settings::ms_since_last_self_save() >= 1500 {
                        sink.emit(BackendEvent::SettingsFileChanged);
                    }
                }
            }
        }
    }
}

fn get_radio_state_sync(kind: windows::Devices::Radios::RadioKind) -> Result<bool, String> {
    use windows::Devices::Radios::{Radio, RadioState};
    let radios = Radio::GetRadiosAsync()
        .and_then(|op| op.join())
        .map_err(|e| e.to_string())?;
    for i in 0..radios.Size().unwrap_or(0) {
        if let Ok(radio) = radios.GetAt(i) {
            if radio.Kind().ok() == Some(kind) {
                return Ok(radio.State().ok() == Some(RadioState::On));
            }
        }
    }
    Ok(false)
}

fn set_radio_state_sync(
    kind: windows::Devices::Radios::RadioKind,
    enabled: bool,
) -> Result<(), String> {
    use windows::Devices::Radios::{Radio, RadioState};
    let radios = Radio::GetRadiosAsync()
        .and_then(|op| op.join())
        .map_err(|e| e.to_string())?;
    for i in 0..radios.Size().unwrap_or(0) {
        if let Ok(radio) = radios.GetAt(i) {
            if radio.Kind().ok() == Some(kind) {
                let target = if enabled {
                    RadioState::On
                } else {
                    RadioState::Off
                };
                let _ = radio.SetStateAsync(target).and_then(|op| op.join());
                return Ok(());
            }
        }
    }
    Ok(())
}

fn open_uri(uri: &str) {
    unsafe {
        let _ = ShellExecuteW(
            None,
            w!("open"),
            &HSTRING::from(uri),
            PCWSTR::null(),
            PCWSTR::null(),
            windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
        );
    }
}

fn send_win_key_combo(vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
        VK_LWIN,
    };
    let make = |k: VIRTUAL_KEY, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: k,
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [
        make(VK_LWIN, false),
        make(VIRTUAL_KEY(vk), false),
        make(VIRTUAL_KEY(vk), true),
        make(VK_LWIN, true),
    ];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

fn send_single_key(vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VIRTUAL_KEY,
    };
    let make = |up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: VIRTUAL_KEY(vk),
                wScan: 0,
                dwFlags: if up {
                    KEYEVENTF_KEYUP
                } else {
                    Default::default()
                },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let inputs = [make(false), make(true)];
    unsafe {
        let _ = SendInput(&inputs, std::mem::size_of::<INPUT>() as i32);
    }
}

struct OverlapProbe {
    self_hwnd: isize,
    mon: RECT,
    strip_l: i32,
    strip_r: i32,
    strip_b: i32,
    overlapped: bool,
    corner_left_covered: bool,
    corner_right_covered: bool,
    any_app_visible: bool,
}

fn is_shell_or_desktop_class(hwnd: HWND) -> bool {
    let mut buf = [0u16; 64];
    let len = unsafe { GetClassNameW(hwnd, &mut buf) };
    if len <= 0 {
        return false;
    }
    let cls = String::from_utf16_lossy(&buf[..len as usize]);
    matches!(
        cls.as_str(),
        "Progman"
            | "WorkerW"
            | "Shell_TrayWnd"
            | "Shell_SecondaryTrayWnd"
            | "BloomNativeIsland"
            | "BloomNativeCorner"
            | "BloomNativeHud"
            | "BloomNativeSettings"
            | "BloomDesktopWidget"
            | "Windows.UI.Core.CoreWindow"
            | "TopLevelWindowForOverflowXamlIsland"
    )
}

unsafe extern "system" fn enum_overlap_proc(hwnd: HWND, lparam: LPARAM) -> BOOL {
    let probe = &mut *(lparam.0 as *mut OverlapProbe);
    if hwnd.0 as isize == probe.self_hwnd {
        return BOOL(1);
    }
    if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
        return BOOL(1);
    }
    let mut cloaked = 0u32;
    if DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED,
        (&mut cloaked as *mut u32).cast(),
        std::mem::size_of::<u32>() as u32,
    )
    .is_ok()
        && cloaked != 0
    {
        return BOOL(1);
    }
    if is_shell_or_desktop_class(hwnd) {
        return BOOL(1);
    }
    let mut rect = RECT::default();
    if GetWindowRect(hwnd, &mut rect).is_err() {
        return BOOL(1);
    }
    let w = rect.right - rect.left;
    let h = rect.bottom - rect.top;
    if w < 100 || h < 60 {
        return BOOL(1);
    }
    let on_primary = rect.right > probe.mon.left + 8
        && rect.left < probe.mon.right - 8
        && rect.bottom > probe.mon.top + 8
        && rect.top < probe.mon.bottom - 8;
    if on_primary {
        probe.any_app_visible = true;
        if rect.left < probe.strip_r
            && rect.right > probe.strip_l
            && rect.top < probe.strip_b
            && rect.bottom > probe.mon.top
        {
            probe.overlapped = true;
        }
        if rect.left < probe.mon.left + 44
            && rect.right > probe.mon.left
            && rect.top < probe.mon.top + 44
            && rect.bottom > probe.mon.top
        {
            probe.corner_left_covered = true;
        }
        if rect.right > probe.mon.right - 44
            && rect.left < probe.mon.right
            && rect.top < probe.mon.top + 44
            && rect.bottom > probe.mon.top
        {
            probe.corner_right_covered = true;
        }
        if probe.overlapped
            && probe.corner_left_covered
            && probe.corner_right_covered
            && probe.any_app_visible
        {
            return BOOL(0);
        }
    }
    BOOL(1)
}

fn overlap_monitor_worker(sink: EventSink, shutdown: Arc<AtomicBool>, self_hwnd: isize, mon: RECT) {
    let mut last_state: Option<(bool, bool, bool, bool, bool)> = None;
    let center_x = (mon.left + mon.right) / 2;

    while !shutdown.load(Ordering::Relaxed) {
        let mut overlapped = false;
        let mut fullscreen = false;
        let mut corner_left_covered = false;
        let mut corner_right_covered = false;
        let mut any_app_visible = false;

        unsafe {
            let fg = GetForegroundWindow();
            if !fg.0.is_null() && fg.0 as isize != self_hwnd && !is_shell_or_desktop_class(fg) {
                let mut rect = RECT::default();
                if GetWindowRect(fg, &mut rect).is_ok() {
                    let on_primary = rect.right > mon.left + 8 && rect.left < mon.right - 8;
                    if on_primary {
                        let covers_primary = rect.left <= mon.left + 2
                            && rect.top <= mon.top + 2
                            && rect.right >= mon.right - 2
                            && rect.bottom >= mon.bottom - 2;
                        let zoomed = IsZoomed(fg).as_bool();
                        if covers_primary && !zoomed {
                            fullscreen = true;
                            overlapped = true;
                            corner_left_covered = true;
                            corner_right_covered = true;
                            any_app_visible = true;
                        } else if zoomed {
                            overlapped = true;
                            corner_left_covered = true;
                            corner_right_covered = true;
                            any_app_visible = true;
                        }
                    }
                }
            }

            if !overlapped || !corner_left_covered || !corner_right_covered || !any_app_visible {
                let mut probe = OverlapProbe {
                    self_hwnd,
                    mon,
                    strip_l: center_x - 160,
                    strip_r: center_x + 160,
                    strip_b: mon.top + 46,
                    overlapped,
                    corner_left_covered,
                    corner_right_covered,
                    any_app_visible,
                };
                let _ = EnumWindows(
                    Some(enum_overlap_proc),
                    LPARAM(&mut probe as *mut OverlapProbe as isize),
                );
                overlapped = probe.overlapped;
                corner_left_covered = probe.corner_left_covered;
                corner_right_covered = probe.corner_right_covered;
                any_app_visible = probe.any_app_visible;
            }
        }

        let state = (
            overlapped,
            fullscreen,
            corner_left_covered,
            corner_right_covered,
            any_app_visible,
        );
        if last_state != Some(state) {
            last_state = Some(state);
            sink.emit(BackendEvent::NotchOverlap {
                overlapped,
                fullscreen,
                corner_left_covered,
                corner_right_covered,
                any_app_visible,
            });
        }

        std::thread::sleep(Duration::from_millis(350));
    }
}

fn mouse_hook_worker(tid_out: Arc<AtomicU32>, shutdown: Arc<AtomicBool>) {
    unsafe {
        let tid = GetCurrentThreadId();
        tid_out.store(tid, Ordering::Relaxed);
        if shutdown.load(Ordering::Relaxed) {
            return;
        }
        let Ok(hhook) = SetWindowsHookExW(WH_MOUSE_LL, Some(low_level_mouse_proc), None, 0) else {
            return;
        };
        HOOK_HANDLE.store(hhook.0 as isize, Ordering::Relaxed);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if shutdown.load(Ordering::Relaxed) {
                break;
            }
        }

        HOOK_HANDLE.store(0, Ordering::Relaxed);
        let _ = UnhookWindowsHookEx(hhook);
    }
}

unsafe extern "system" fn low_level_mouse_proc(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code >= 0 {
        let msg = wparam.0 as u32;
        let info = &*(lparam.0 as *const MSLLHOOKSTRUCT);
        let x = info.pt.x;
        let y = info.pt.y;

        if msg == WM_MOUSEMOVE {
            let in_hotzone = y <= HOOK_HOTZONE_BOTTOM.load(Ordering::Relaxed)
                && y >= HOOK_HOTZONE_TOP.load(Ordering::Relaxed)
                && x >= HOOK_HOTZONE_LEFT.load(Ordering::Relaxed)
                && x <= HOOK_HOTZONE_RIGHT.load(Ordering::Relaxed);
            let prev = HOOK_LAST_EDGE_HOVER.swap(in_hotzone, Ordering::Relaxed);
            if prev != in_hotzone {
                emit_from_hook(BackendEvent::EdgeHover(in_hotzone));
            }
            let in_hud_y = y >= HOOK_HUD_TOP.load(Ordering::Relaxed)
                && y <= HOOK_HUD_BOTTOM.load(Ordering::Relaxed);
            let hud_left = in_hud_y && x <= HOOK_MON_LEFT.load(Ordering::Relaxed) + 4;
            let hud_right = in_hud_y && x >= HOOK_MON_RIGHT.load(Ordering::Relaxed) - 4;
            let prev_l = HOOK_LAST_HUD_LEFT.swap(hud_left, Ordering::Relaxed);
            let prev_r = HOOK_LAST_HUD_RIGHT.swap(hud_right, Ordering::Relaxed);
            if prev_l != hud_left || prev_r != hud_right {
                emit_from_hook(BackendEvent::HudEdgeHover {
                    left: hud_left,
                    right: hud_right,
                });
            }
        } else if (msg == WM_LBUTTONDOWN || msg == WM_RBUTTONDOWN)
            && HOOK_ISLAND_EXPANDED.load(Ordering::Relaxed)
        {
            let inside = x >= HOOK_ISLAND_L.load(Ordering::Relaxed)
                && x <= HOOK_ISLAND_R.load(Ordering::Relaxed)
                && y >= HOOK_ISLAND_T.load(Ordering::Relaxed)
                && y <= HOOK_ISLAND_B.load(Ordering::Relaxed);
            if !inside {
                emit_from_hook(BackendEvent::OutsideClick);
            }
        }
    }

    let h = HOOK_HANDLE.load(Ordering::Relaxed);
    CallNextHookEx(Some(HHOOK(h as *mut _)), code, wparam, lparam)
}

fn emit_from_hook(event: BackendEvent) {
    if let Ok(guard) = HOOK_EVENT_TX.try_lock() {
        if let Some(ref tx) = *guard {
            if tx.send(event).is_ok() {
                let hwnd = HOOK_TARGET_HWND.load(Ordering::Relaxed);
                if hwnd != 0 {
                    unsafe {
                        let _ = PostMessageW(
                            Some(HWND(hwnd as *mut _)),
                            WM_APP_BACKEND_EVENT,
                            WPARAM(0),
                            LPARAM(0),
                        );
                    }
                }
            }
        }
    }
}
