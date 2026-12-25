use super::*;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex};
use windows::Foundation::{TimeSpan, TypedEventHandler, Uri};
use windows::Media::*;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::System::WinRT::{ISystemMediaTransportControlsInterop, RO_INIT_MULTITHREADED, RoInitialize};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HSTRING, factory, w};

#[derive(Default)]
struct Shared {
    state: Mutex<MprisState>,
    window: AtomicIsize,
}

#[derive(Clone)]
pub struct MprisService {
    shared: Arc<Shared>,
}

impl MprisService {
    pub fn start(_rt: Handle, commands: mpsc::UnboundedSender<MprisCommand>) -> Self {
        let shared = Arc::new(Shared::default());
        let s = shared.clone();
        let _ = std::thread::Builder::new().name("orang-smtc".into()).spawn(move || {
            if let Err(e) = run(&s, commands) {
                eprintln!("media controls unavailable: {e}");
            }
        });
        Self { shared }
    }

    pub fn channel(rt: Handle) -> (Self, mpsc::UnboundedReceiver<MprisCommand>) {
        let (tx, rx) = mpsc::unbounded_channel();
        (Self::start(rt, tx), rx)
    }

    pub fn update(&self, state: MprisState) {
        let changed = {
            let mut old = self.shared.state.lock().unwrap();
            let changed = *old != state;
            *old = state;
            changed
        };
        let window = self.shared.window.load(Ordering::Acquire);
        if changed && window != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(window as _)), WM_APP, WPARAM(0), LPARAM(0)) };
        }
    }
}

fn span(secs: f64) -> TimeSpan {
    TimeSpan { Duration: (secs.max(0.0) * 1e7) as i64 }
}

fn run(shared: &Shared, commands: mpsc::UnboundedSender<MprisCommand>) -> windows::core::Result<()> {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED)?;
        // the controls need a window, a hidden one keeps this off the ui thread
        let window = CreateWindowExW(WINDOW_EX_STYLE(0), w!("Static"), w!("OrangPlayer media"), WS_POPUP, 0, 0, 0, 0, None, None, None, None)?;
        let interop = factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let controls: SystemMediaTransportControls = interop.GetForWindow(window)?;
        listen(&controls, commands)?;
        shared.window.store(window.0 as isize, Ordering::Release);
        let _ = PostMessageW(Some(window), WM_APP, WPARAM(0), LPARAM(0));
        let mut shown = MprisState { duration: -1.0, ..Default::default() };
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd == window && msg.message == WM_APP {
                let state = shared.state.lock().unwrap().clone();
                let _ = show(&controls, &shown, &state);
                // the overlay counts on by itself, so only jumps are sent
                let position = if moved(&shown, &state) { state.position } else { shown.position };
                shown = MprisState { position, ..state };
            } else {
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(())
}

// microsoft wants the timeline every 5 seconds
fn moved(old: &MprisState, new: &MprisState) -> bool {
    old.track.as_ref().map(Track::key) != new.track.as_ref().map(Track::key)
        || (old.duration - new.duration).abs() > 0.01
        || new.position < old.position
        || new.position > old.position + 5.0
        || old.paused != new.paused
}

fn listen(c: &SystemMediaTransportControls, commands: mpsc::UnboundedSender<MprisCommand>) -> windows::core::Result<()> {
    let tx = commands.clone();
    c.ButtonPressed(&TypedEventHandler::new(move |_, e: windows::core::Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
        let command = match e.ok()?.Button()? {
            SystemMediaTransportControlsButton::Play => MprisCommand::Play,
            SystemMediaTransportControlsButton::Pause => MprisCommand::Pause,
            SystemMediaTransportControlsButton::Stop => MprisCommand::Stop,
            SystemMediaTransportControlsButton::Next => MprisCommand::Next,
            SystemMediaTransportControlsButton::Previous => MprisCommand::Previous,
            _ => return Ok(()),
        };
        let _ = tx.send(command);
        Ok(())
    }))?;
    let tx = commands.clone();
    // older windows doesnt have the rest, so errors are fine
    let _ = c.PlaybackPositionChangeRequested(&TypedEventHandler::new(move |_, e: windows::core::Ref<PlaybackPositionChangeRequestedEventArgs>| {
        let _ = tx.send(MprisCommand::SetPosition(e.ok()?.RequestedPlaybackPosition()?.Duration as f64 / 1e7));
        Ok(())
    }));
    let tx = commands.clone();
    let _ = c.ShuffleEnabledChangeRequested(&TypedEventHandler::new(move |_, e: windows::core::Ref<ShuffleEnabledChangeRequestedEventArgs>| {
        let _ = tx.send(MprisCommand::SetShuffle(e.ok()?.RequestedShuffleEnabled()?));
        Ok(())
    }));
    let tx = commands;
    let _ = c.AutoRepeatModeChangeRequested(&TypedEventHandler::new(move |_, e: windows::core::Ref<AutoRepeatModeChangeRequestedEventArgs>| {
        let mode = match e.ok()?.RequestedAutoRepeatMode()? {
            MediaPlaybackAutoRepeatMode::Track => "Track",
            MediaPlaybackAutoRepeatMode::List => "Playlist",
            _ => "None",
        };
        let _ = tx.send(MprisCommand::SetLoopStatus(mode.into()));
        Ok(())
    }));
    Ok(())
}

fn show(c: &SystemMediaTransportControls, old: &MprisState, new: &MprisState) -> windows::core::Result<()> {
    let first = old.duration < 0.0;
    let track = new.track.as_ref().filter(|t| !t.is_empty());
    if first {
        c.SetIsPlayEnabled(true)?;
        c.SetIsPauseEnabled(true)?;
        c.SetIsNextEnabled(true)?;
        c.SetIsPreviousEnabled(true)?;
        c.SetIsStopEnabled(true)?;
    }
    c.SetIsEnabled(track.is_some())?;
    let Some(track) = track else { return c.SetPlaybackStatus(MediaPlaybackStatus::Closed) };
    c.SetPlaybackStatus(if new.paused { MediaPlaybackStatus::Paused } else { MediaPlaybackStatus::Playing })?;

    let same = old.track.as_ref().is_some_and(|o| o.key() == track.key() && o.title == track.title && o.artist == track.artist && o.art == track.art);
    if !same {
        let d = c.DisplayUpdater()?;
        d.ClearAll()?;
        d.SetType(MediaPlaybackType::Music)?;
        let m = d.MusicProperties()?;
        m.SetTitle(&HSTRING::from(&track.title))?;
        m.SetArtist(&HSTRING::from(&track.artist))?;
        m.SetAlbumTitle(&HSTRING::from(&track.album))?;
        if let Ok(art) = cover(&track.art) {
            let _ = d.SetThumbnail(&art);
        }
        d.Update()?;
    }
    if first || moved(old, new) {
        let t = SystemMediaTransportControlsTimelineProperties::new()?;
        t.SetEndTime(span(new.duration))?;
        t.SetMaxSeekTime(span(new.duration))?;
        t.SetPosition(span(new.position))?;
        let _ = c.UpdateTimelineProperties(&t);
    }
    if first || old.speed != new.speed {
        let _ = c.SetPlaybackRate(new.speed);
    }
    if first || old.shuffle != new.shuffle {
        let _ = c.SetShuffleEnabled(new.shuffle);
    }
    if first || old.repeat != new.repeat {
        let _ = c.SetAutoRepeatMode(match new.repeat.as_str() {
            "one" => MediaPlaybackAutoRepeatMode::Track,
            "all" => MediaPlaybackAutoRepeatMode::List,
            _ => MediaPlaybackAutoRepeatMode::None,
        });
    }
    Ok(())
}

fn cover(art: &str) -> windows::core::Result<RandomAccessStreamReference> {
    if art.starts_with("http") {
        return RandomAccessStreamReference::CreateFromUri(&Uri::CreateUri(&HSTRING::from(art))?);
    }
    let bytes = std::fs::read(crate::paths::from_file_url(art))?;
    let stream = InMemoryRandomAccessStream::new()?;
    let writer = DataWriter::CreateDataWriter(&stream)?;
    writer.WriteBytes(&bytes)?;
    writer.StoreAsync()?.join()?;
    writer.DetachStream()?;
    stream.Seek(0)?;
    RandomAccessStreamReference::CreateFromStream(&stream)
}
