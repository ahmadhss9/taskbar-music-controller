use crate::config::wide;
use std::{
    path::Path,
    ptr::null_mut,
    sync::mpsc::{self, Receiver, Sender},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, INVALID_HANDLE_VALUE},
    System::{
        Com::CoTaskMemFree,
        Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
            TH32CS_SNAPPROCESS,
        },
        Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW},
    },
    UI::{
        Shell::{
            SHFILEINFOW, SHGFI_DISPLAYNAME, SHGFI_ICON, SHGFI_PIDL, SHGetFileInfoW,
            SHParseDisplayName,
        },
        WindowsAndMessaging::{DestroyIcon, HICON, PostMessageW, WM_APP},
    },
};

pub const READY: u32 = WM_APP + 1;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Control {
    Previous,
    PlayPause,
    Next,
}

pub enum Request {
    SessionsChanged,
    TrackChanged(usize),
    PlaybackChanged(usize),
    TimelineChanged(usize),
    Seek(usize, u64, f64),
    Select(Option<usize>),
    Control(usize, Control),
}

pub struct Source {
    pub key: usize,
    pub name: String,
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Track {
    pub title: String,
    pub artist: String,
}

#[derive(Default)]
pub struct Snapshot {
    pub sources: Vec<Source>,
    pub selected: Option<usize>,
    pub manual: bool,
    pub name: String,
    pub icon: Icon,
    pub track: Track,
    pub playing: bool,
    pub previous: bool,
    pub toggle: bool,
    pub next: bool,
    pub ready: bool,
    pub revision: u64,
    pub timeline: Option<Timeline>,
}

impl Snapshot {
    pub fn enabled(&self, control: Control) -> bool {
        match control {
            Control::Previous => self.previous,
            Control::PlayPause => self.toggle,
            Control::Next => self.next,
        }
    }
}

const TICKS_PER_SECOND: f64 = 10_000_000.0;
const WINDOWS_EPOCH_SECONDS: u64 = 11_644_473_600;

#[derive(Clone)]
pub struct Timeline {
    start: i64,
    end: i64,
    position: f64,
    sampled: Instant,
    rate: f64,
    seek_range: Option<(i64, i64)>,
}

impl Timeline {
    fn read(session: &Session, rate: f64, can_seek: bool) -> Option<Self> {
        let timeline = session.GetTimelineProperties().ok()?;
        let start = timeline.StartTime().ok()?.Duration;
        let end = timeline.EndTime().ok()?.Duration;
        if end <= start {
            return None;
        }
        let position = timeline.Position().ok()?.Duration;
        let sampled = Instant::now();
        let last_updated = timeline
            .LastUpdatedTime()
            .ok()
            .map_or(0, |time| time.UniversalTime);
        let elapsed_ticks = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .filter(|_| last_updated > 0)
            .map_or(0.0, |now| {
                let ticks = (now.as_secs_f64() + WINDOWS_EPOCH_SECONDS as f64) * TICKS_PER_SECOND;
                (ticks - last_updated as f64).max(0.0)
            });
        let seek_range = can_seek.then(|| {
            let min = timeline
                .MinSeekTime()
                .ok()
                .map_or(start, |time| time.Duration)
                .max(start);
            let max = timeline
                .MaxSeekTime()
                .ok()
                .map_or(end, |time| time.Duration)
                .min(end);
            if max > min { (min, max) } else { (start, end) }
        });
        Some(Self {
            start,
            end,
            sampled,
            rate,
            seek_range,
            position: (position as f64 + elapsed_ticks * rate).clamp(start as f64, end as f64),
        })
    }

    pub fn fraction(&self) -> f64 {
        let position =
            self.position + self.sampled.elapsed().as_secs_f64() * self.rate * TICKS_PER_SECOND;
        ((position - self.start as f64) / (self.end as f64 - self.start as f64)).clamp(0.0, 1.0)
    }

    pub fn seekable(&self) -> bool {
        self.seek_range.is_some()
    }

    fn target(&self, fraction: f64) -> Option<i64> {
        let (min, max) = self.seek_range?;
        let fraction = fraction.clamp(0.0, 1.0);
        let position = self.start as f64 + fraction * (self.end as f64 - self.start as f64);
        Some((position.round() as i64).clamp(min, max))
    }
}

// Shell icon ownership transfers across the channel, then lives on the UI thread.
#[derive(Default)]
pub struct Icon(pub usize);

impl Drop for Icon {
    fn drop(&mut self) {
        if self.0 != 0 {
            unsafe { DestroyIcon(self.0 as HICON) };
        }
    }
}

struct Entry {
    key: usize,
    session: Session,
    app_id: String,
    name: String,
    track_event: Option<i64>,
    playback_event: Option<i64>,
    timeline_event: Option<i64>,
}

impl Drop for Entry {
    fn drop(&mut self) {
        if let Some(token) = self.track_event {
            let _ = self.session.RemoveMediaPropertiesChanged(token);
        }
        if let Some(token) = self.playback_event {
            let _ = self.session.RemovePlaybackInfoChanged(token);
        }
        if let Some(token) = self.timeline_event {
            let _ = self.session.RemoveTimelinePropertiesChanged(token);
        }
    }
}

pub fn connect(hwnd: usize) -> (Sender<Request>, Receiver<Snapshot>) {
    let (requests, inbox) = mpsc::channel();
    let (outbox, snapshots) = mpsc::channel();
    let events = requests.clone();
    std::thread::spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() {
            run(hwnd, inbox, events, outbox);
            CoUninitialize();
        }
    });
    (requests, snapshots)
}

struct State {
    entries: Vec<Entry>,
    serial: usize,
    manual: Option<usize>,
    active: Option<usize>,
    track: Track,
    revision: u64,
}

impl State {
    fn rebind(&mut self, manager: &Manager, events: &Sender<Request>) {
        let Ok(sessions) = manager.GetSessions() else {
            return;
        };
        let mut old = std::mem::take(&mut self.entries);
        for session in sessions {
            if let Some(index) = old.iter().position(|entry| entry.session == session) {
                self.entries.push(old.remove(index));
                continue;
            }
            self.serial += 1;
            let key = self.serial;
            let app_id = session
                .SourceAppUserModelId()
                .map(|id| id.to_string())
                .unwrap_or_default();
            let name = shell_info(&app_id, SHGFI_DISPLAYNAME)
                .map(|info| {
                    String::from_utf16_lossy(&info.szDisplayName)
                        .trim_end_matches('\0')
                        .to_owned()
                })
                .filter(|name| !name.is_empty())
                .unwrap_or_else(|| app_name(&app_id));
            let tx = events.clone();
            let track_event = session
                .MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.send(Request::TrackChanged(key));
                    Ok(())
                }))
                .ok();
            let tx = events.clone();
            let playback_event = session
                .PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.send(Request::PlaybackChanged(key));
                    Ok(())
                }))
                .ok();
            let tx = events.clone();
            let timeline_event = session
                .TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| {
                    let _ = tx.send(Request::TimelineChanged(key));
                    Ok(())
                }))
                .ok();
            self.entries.push(Entry {
                key,
                session,
                app_id,
                name,
                track_event,
                playback_event,
                timeline_event,
            });
        }
        if let Some(key) = self.manual
            && !self.entries.iter().any(|entry| entry.key == key)
        {
            self.manual = old.iter().find(|entry| entry.key == key).and_then(|old| {
                let mut matches = self
                    .entries
                    .iter()
                    .filter(|entry| entry.app_id == old.app_id);
                let entry = matches.next()?;
                matches.next().is_none().then_some(entry.key)
            });
        }
    }

    fn update(&mut self, manager: &Manager, refresh_track: bool) -> Snapshot {
        let current = manager.GetCurrentSession().ok();
        let entry = self
            .entries
            .iter()
            .find(|entry| Some(entry.key) == self.manual)
            .or_else(|| {
                self.entries
                    .iter()
                    .find(|entry| Some(&entry.session) == current.as_ref())
            })
            .or_else(|| self.entries.first());
        let selection = entry.map(|entry| entry.key);
        let changed = selection != self.active;
        self.active = selection;

        let mut snapshot = Snapshot {
            sources: self
                .entries
                .iter()
                .map(|entry| Source {
                    key: entry.key,
                    name: entry.name.clone(),
                })
                .collect(),
            selected: selection,
            manual: self.manual.is_some(),
            ready: true,
            ..Snapshot::default()
        };

        if let Some(entry) = entry {
            if changed {
                snapshot.icon = Icon(
                    shell_info(&entry.app_id, SHGFI_ICON).map_or(0, |info| info.hIcon as usize),
                );
            }
            if changed || refresh_track {
                let updated = track(&entry.session);
                if changed || self.track != updated {
                    self.revision += 1;
                }
                self.track = updated;
            }
            snapshot.revision = self.revision;
            snapshot.track = self.track.clone();
            snapshot.name = entry.name.clone();
            if let Ok(info) = entry.session.GetPlaybackInfo() {
                snapshot.playing = info.PlaybackStatus().ok() == Some(Status::Playing);
                let controls = info.Controls().ok();
                let rate = if snapshot.playing {
                    info.PlaybackRate()
                        .and_then(|rate| rate.Value())
                        .ok()
                        .filter(|rate| rate.is_finite())
                        .unwrap_or(1.0)
                } else {
                    0.0
                };
                let can_seek = controls
                    .as_ref()
                    .is_some_and(|controls| controls.IsPlaybackPositionEnabled().unwrap_or(false));
                snapshot.timeline = Timeline::read(&entry.session, rate, can_seek);
                if let Some(controls) = controls {
                    snapshot.previous = controls.IsPreviousEnabled().unwrap_or(false);
                    snapshot.next = controls.IsNextEnabled().unwrap_or(false);
                    snapshot.toggle = controls.IsPlayPauseToggleEnabled().unwrap_or(false)
                        || if snapshot.playing {
                            controls.IsPauseEnabled().unwrap_or(false)
                        } else {
                            controls.IsPlayEnabled().unwrap_or(false)
                        };
                }
            }
        }
        snapshot
    }
}

fn run(hwnd: usize, inbox: Receiver<Request>, events: Sender<Request>, outbox: Sender<Snapshot>) {
    let manager = loop {
        if let Ok(manager) = Manager::RequestAsync().and_then(|op| op.join()) {
            break manager;
        }
        std::thread::sleep(Duration::from_secs(5));
    };
    let tx = events.clone();
    let current_token = manager
        .CurrentSessionChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx.send(Request::SessionsChanged);
            Ok(())
        }))
        .ok();
    let tx = events.clone();
    let sessions_token = manager
        .SessionsChanged(&TypedEventHandler::new(move |_, _| {
            let _ = tx.send(Request::SessionsChanged);
            Ok(())
        }))
        .ok();

    let mut state = State {
        entries: Vec::new(),
        serial: 0,
        manual: None,
        active: None,
        track: Track::default(),
        revision: 0,
    };
    state.rebind(&manager, &events);
    let mut refresh_track = true;
    loop {
        let snapshot = state.update(&manager, refresh_track);
        let timeline = snapshot.timeline.clone();
        if outbox.send(snapshot).is_err() {
            break;
        }
        if unsafe { PostMessageW(hwnd as _, READY, 0, 0) } == 0 {
            break;
        }
        refresh_track = false;
        loop {
            let Ok(request) = inbox.recv() else { return };
            match request {
                Request::SessionsChanged => state.rebind(&manager, &events),
                Request::TrackChanged(key) if Some(key) == state.active => refresh_track = true,
                Request::PlaybackChanged(key) | Request::TimelineChanged(key)
                    if Some(key) == state.active => {}
                Request::Seek(key, revision, fraction)
                    if Some(key) == state.active && revision == state.revision =>
                {
                    if let Some(entry) = state.entries.iter().find(|entry| entry.key == key)
                        && let Some(position) =
                            timeline.as_ref().and_then(|time| time.target(fraction))
                    {
                        let _ = entry
                            .session
                            .TryChangePlaybackPositionAsync(position)
                            .and_then(|op| op.join());
                    }
                }
                Request::Select(key)
                    if key.is_none()
                        || state.entries.iter().any(|entry| Some(entry.key) == key) =>
                {
                    state.manual = key;
                }
                Request::Control(key, action) if Some(key) == state.active => {
                    if let Some(entry) = state.entries.iter().find(|entry| entry.key == key) {
                        control(&entry.session, action);
                    }
                }
                _ => continue,
            }
            break;
        }
    }
    if let Some(token) = current_token {
        let _ = manager.RemoveCurrentSessionChanged(token);
    }
    if let Some(token) = sessions_token {
        let _ = manager.RemoveSessionsChanged(token);
    }
}

fn track(session: &Session) -> Track {
    session
        .TryGetMediaPropertiesAsync()
        .and_then(|op| op.join())
        .map(|p| Track {
            title: p.Title().map(|s| s.to_string()).unwrap_or_default(),
            artist: p.Artist().map(|s| s.to_string()).unwrap_or_default(),
        })
        .unwrap_or_default()
}

fn control(session: &Session, action: Control) {
    let op = match action {
        Control::Previous => session.TrySkipPreviousAsync(),
        Control::Next => session.TrySkipNextAsync(),
        Control::PlayPause => {
            let Ok(info) = session.GetPlaybackInfo() else {
                return;
            };
            if info
                .Controls()
                .and_then(|c| c.IsPlayPauseToggleEnabled())
                .unwrap_or(false)
            {
                session.TryTogglePlayPauseAsync()
            } else if info.PlaybackStatus().ok() == Some(Status::Playing) {
                session.TryPauseAsync()
            } else {
                session.TryPlayAsync()
            }
        }
    };
    let _ = op.and_then(|op| op.join());
}

fn shell_info(id: &str, flags: u32) -> Option<SHFILEINFOW> {
    if id.is_empty() {
        return None;
    }
    let mut info = SHFILEINFOW::default();
    unsafe {
        let size = std::mem::size_of_val(&info) as u32;
        if Path::new(id).is_absolute() {
            return (SHGetFileInfoW(wide(id).as_ptr(), 0, &mut info, size, flags) != 0)
                .then_some(info);
        }
        let mut item = null_mut();
        if SHParseDisplayName(
            wide(format!("shell:AppsFolder\\{id}")).as_ptr(),
            null_mut(),
            &mut item,
            0,
            null_mut(),
        ) < 0
        {
            let path = process_path(id)?;
            return (SHGetFileInfoW(path.as_ptr(), 0, &mut info, size, flags) != 0).then_some(info);
        }
        let found = SHGetFileInfoW(item.cast(), 0, &mut info, size, flags | SHGFI_PIDL) != 0;
        CoTaskMemFree(item.cast());
        found.then_some(info)
    }
}

fn process_path(id: &str) -> Option<Vec<u16>> {
    if id.contains(['!', ':', '/', '\\']) {
        return None;
    }
    let name = id.to_ascii_lowercase();
    let image = if name == "microsoft.microsoftedge" {
        "msedge.exe".to_owned()
    } else if name.ends_with(".exe") {
        name
    } else {
        format!("{name}.exe")
    };
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut more = Process32FirstW(snapshot, &mut entry);
        let mut found = None;
        while more != 0 {
            let exe = String::from_utf16_lossy(&entry.szExeFile);
            if exe.trim_end_matches('\0').eq_ignore_ascii_case(&image) {
                let process =
                    OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, entry.th32ProcessID);
                if !process.is_null() {
                    let mut path = [0u16; 1024];
                    let mut len = path.len() as u32;
                    let ok =
                        QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len) != 0;
                    CloseHandle(process);
                    if ok {
                        found = Some(path[..=len as usize].to_vec());
                        break;
                    }
                }
            }
            more = Process32NextW(snapshot, &mut entry);
        }
        CloseHandle(snapshot);
        found
    }
}

fn app_name(id: &str) -> String {
    let name = id.rsplit(['\\', '/']).next().unwrap_or(id);
    let short = name.split('_').next().unwrap_or(name);
    short
        .strip_suffix(".exe")
        .unwrap_or(short)
        .split('!')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or("Media app")
        .to_owned()
}
