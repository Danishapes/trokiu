//! Audio de la pantalla compartida: todo lo que suena en el PC MENOS Trokiu
//! (si no, los demás se escucharían a sí mismos). Usa la captura por proceso
//! de Windows 10 2004+ ("process loopback", la misma que usa OBS).
//! Entrega audio mono a 48 kHz en una cola compartida.

use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

/// Captura en marcha. Al soltarla, se detiene.
pub struct Loopback {
    pub ring: Arc<Mutex<VecDeque<f32>>>,
    stop: Arc<AtomicBool>,
}

impl Drop for Loopback {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

#[cfg(windows)]
pub fn start() -> Result<Loopback, String> {
    let ring = Arc::new(Mutex::new(VecDeque::with_capacity(48_000)));
    let stop = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<Result<(), String>>();
    let (r2, s2) = (ring.clone(), stop.clone());
    std::thread::Builder::new()
        .name("trokiu-audio-pantalla".into())
        .spawn(move || {
            if let Err(e) = imp::run(&r2, &s2, &ready_tx) {
                let _ = ready_tx.send(Err(e));
            }
        })
        .map_err(|e| e.to_string())?;
    match ready_rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(Ok(())) => Ok(Loopback { ring, stop }),
        Ok(Err(e)) => Err(e),
        Err(_) => {
            stop.store(true, Ordering::Relaxed);
            Err("Windows no respondió al pedir el audio de la pantalla".into())
        }
    }
}

#[cfg(not(windows))]
pub fn start() -> Result<Loopback, String> {
    Err("El audio de la pantalla solo funciona en Windows".into())
}

#[cfg(windows)]
mod imp {
    use std::{
        collections::VecDeque,
        sync::{
            Mutex,
            atomic::{AtomicBool, Ordering},
            mpsc::Sender,
        },
    };

    use windows::{
        Win32::{
            Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0},
            Media::Audio::{
                AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS,
                AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
                ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation, IActivateAudioInterfaceCompletionHandler,
                IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient, IAudioClient,
                PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE, VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
            },
            System::{
                Com::{BLOB, COINIT_MULTITHREADED, CoInitializeEx, StructuredStorage::PROPVARIANT},
                Threading::{CreateEventW, GetCurrentProcessId, SetEvent, WaitForSingleObject},
            },
        },
        core::{HRESULT, IUnknown, Interface, Ref, implement},
    };

    /// Avisa cuando Windows terminó de activar la captura.
    #[implement(IActivateAudioInterfaceCompletionHandler)]
    struct Done(HANDLE);

    impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
        fn ActivateCompleted(&self, _op: Ref<'_, IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
            unsafe { SetEvent(self.0) }
        }
    }

    /// PROPVARIANT con un BLOB (así se pasan los parámetros de activación).
    #[repr(C)]
    struct BlobVariant {
        vt: u16,
        r1: u16,
        r2: u16,
        r3: u16,
        blob: BLOB,
    }

    const VT_BLOB: u16 = 65;

    pub fn run(ring: &Mutex<VecDeque<f32>>, stop: &AtomicBool, ready: &Sender<Result<(), String>>) -> Result<(), String> {
        let err = |what: &str, e: windows::core::Error| format!("Audio de la pantalla ({what}): {}", e.message());
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let params = AUDIOCLIENT_ACTIVATION_PARAMS {
                ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
                Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                    ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                        TargetProcessId: GetCurrentProcessId(),
                        ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
                    },
                },
            };
            let var = BlobVariant {
                vt: VT_BLOB,
                r1: 0,
                r2: 0,
                r3: 0,
                blob: BLOB {
                    cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                    pBlobData: &params as *const _ as *mut u8,
                },
            };
            let done_ev = CreateEventW(None, false, false, None).map_err(|e| err("evento", e))?;
            let handler: IActivateAudioInterfaceCompletionHandler = Done(done_ev).into();
            let op = ActivateAudioInterfaceAsync(
                VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
                &IAudioClient::IID,
                Some(&var as *const BlobVariant as *const PROPVARIANT),
                &handler,
            )
            .map_err(|e| err("activar", e))?;
            WaitForSingleObject(done_ev, 5000);
            let _ = CloseHandle(done_ev);
            let mut hr = HRESULT(0);
            let mut unk: Option<IUnknown> = None;
            op.GetActivateResult(&mut hr, &mut unk).map_err(|e| err("resultado", e))?;
            hr.ok().map_err(|e| err("Windows 10 2004 o más nuevo", e))?;
            let client: IAudioClient = unk.ok_or("Audio de la pantalla: sin cliente")?.cast().map_err(|e| err("cliente", e))?;

            // 48 kHz, estéreo, float: Windows convierte si hace falta
            let fmt = WAVEFORMATEX {
                wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
                nChannels: 2,
                nSamplesPerSec: 48_000,
                nAvgBytesPerSec: 48_000 * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                    200_000, // 20 ms (en unidades de 100 ns)
                    0,
                    &fmt,
                    None,
                )
                .map_err(|e| err("iniciar", e))?;
            let ev = CreateEventW(None, false, false, None).map_err(|e| err("evento", e))?;
            client.SetEventHandle(ev).map_err(|e| err("evento", e))?;
            let cap: IAudioCaptureClient = client.GetService().map_err(|e| err("captura", e))?;
            client.Start().map_err(|e| err("empezar", e))?;
            let _ = ready.send(Ok(()));

            while !stop.load(Ordering::Relaxed) {
                if WaitForSingleObject(ev, 100) != WAIT_OBJECT_0 {
                    continue;
                }
                loop {
                    let Ok(n) = cap.GetNextPacketSize() else { break };
                    if n == 0 {
                        break;
                    }
                    let mut data: *mut u8 = std::ptr::null_mut();
                    let mut frames = 0u32;
                    let mut flags = 0u32;
                    if cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None).is_err() {
                        break;
                    }
                    if let Ok(mut q) = ring.lock() {
                        if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                            q.extend(std::iter::repeat_n(0.0, frames as usize));
                        } else {
                            let s = std::slice::from_raw_parts(data as *const f32, frames as usize * 2);
                            q.extend(s.chunks_exact(2).map(|c| (c[0] + c[1]) * 0.5));
                        }
                        // Como mucho 1 s guardado (si nadie lo saca, se descarta lo viejo)
                        let extra = q.len().saturating_sub(48_000);
                        q.drain(..extra);
                    }
                    let _ = cap.ReleaseBuffer(frames);
                }
            }
            let _ = client.Stop();
            let _ = CloseHandle(ev);
        }
        Ok(())
    }
}
