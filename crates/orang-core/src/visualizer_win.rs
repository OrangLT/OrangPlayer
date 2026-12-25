use super::*;
use std::mem::ManuallyDrop;
use windows::Win32::Foundation::{CloseHandle, E_FAIL, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{BLOB, CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{Interface, Ref, Result, implement};

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated(std::sync::mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(&self, _: Ref<IActivateAudioInterfaceAsyncOperation>) -> Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

// only this app and its helpers, needs windows 10 2004
unsafe fn own_audio() -> Result<IAudioClient> {
    let mut params = AUDIOCLIENT_ACTIVATION_PARAMS { ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, ..Default::default() };
    params.Anonymous.ProcessLoopbackParams = AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
        TargetProcessId: unsafe { GetCurrentProcessId() },
        ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    };
    // never dropped, it would free the blob that lives on our stack
    let mut v = ManuallyDrop::new(PROPVARIANT::default());
    unsafe {
        let inner = &mut *v.Anonymous.Anonymous;
        inner.vt = VT_BLOB;
        inner.Anonymous.blob = BLOB { cbSize: size_of_val(&params) as u32, pBlobData: (&raw mut params).cast() };
        let (tx, rx) = std::sync::mpsc::channel();
        let done: IActivateAudioInterfaceCompletionHandler = Activated(tx).into();
        let op = ActivateAudioInterfaceAsync(VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, &IAudioClient::IID, Some(&raw const *v), &done)?;
        rx.recv_timeout(Duration::from_secs(3)).map_err(|_| E_FAIL)?;
        let (mut hr, mut client) = (E_FAIL, None);
        op.GetActivateResult(&mut hr, &mut client)?;
        hr.ok()?;
        client.ok_or(E_FAIL)?.cast()
    }
}

unsafe fn speakers() -> Result<IAudioClient> {
    unsafe {
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        devices.GetDefaultAudioEndpoint(eRender, eConsole)?.Activate(CLSCTX_ALL, None)
    }
}

unsafe fn open(client: Result<IAudioClient>, ready: HANDLE) -> Result<(IAudioClient, IAudioCaptureClient)> {
    let client = client?;
    let format = WAVEFORMATEX {
        wFormatTag: 3, // float
        nChannels: 1,
        nSamplesPerSec: RATE as u32,
        nAvgBytesPerSec: RATE as u32 * 4,
        nBlockAlign: 4,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let flags = AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    unsafe {
        client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &format, None)?; // 20 ms
        client.SetEventHandle(ready)?;
        let capture = client.GetService()?;
        client.Start()?;
        Ok((client, capture))
    }
}

pub fn start(stop: Arc<AtomicBool>, visualizer: Weak<VisualizerInner>) {
    let _ = std::thread::Builder::new().name("orang-visualizer-wasapi".into()).spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        if let Ok(ready) = CreateEventW(None, false, false, None) {
            let mut told = false;
            while !stop.load(Ordering::Relaxed) {
                match open(own_audio(), ready).or_else(|_| open(speakers(), ready)) {
                    Ok((client, capture)) => {
                        listen(&capture, ready, &stop, &visualizer);
                        let _ = client.Stop();
                    }
                    Err(e) => {
                        // the sound service may be starting again
                        if !told {
                            eprintln!("visualizer has no sound: {e}");
                            told = true;
                        }
                        std::thread::sleep(Duration::from_secs(2));
                    }
                }
            }
            let _ = CloseHandle(ready);
        }
        CoUninitialize();
    });
}

// returns when stopped or when the speakers were unplugged
unsafe fn listen(capture: &IAudioCaptureClient, ready: HANDLE, stop: &AtomicBool, visualizer: &Weak<VisualizerInner>) {
    while !stop.load(Ordering::Relaxed) {
        unsafe {
            if WaitForSingleObject(ready, 100) != WAIT_OBJECT_0 {
                continue;
            }
            loop {
                let (mut data, mut frames, mut state) = (std::ptr::null_mut(), 0, 0);
                if let Err(e) = capture.GetBuffer(&mut data, &mut frames, &mut state, None, None) {
                    if [AUDCLNT_E_DEVICE_INVALIDATED, AUDCLNT_E_SERVICE_NOT_RUNNING].contains(&e.code()) {
                        std::thread::sleep(Duration::from_millis(500));
                        return;
                    }
                    break;
                }
                if frames == 0 {
                    break;
                }
                let silent = state & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                if let Some(v) = visualizer.upgrade() {
                    let mut taps = v.taps.lock().unwrap();
                    let tap = taps.entry(0).or_insert_with(Tap::new);
                    for i in 0..frames as usize {
                        tap.ring[tap.pos] = if silent { 0.0 } else { *data.cast::<f32>().add(i) };
                        tap.pos = (tap.pos + 1) % WINDOW;
                    }
                    tap.last = Some(Instant::now());
                    tap.ready = true;
                }
                let _ = capture.ReleaseBuffer(frames);
            }
        }
    }
}
