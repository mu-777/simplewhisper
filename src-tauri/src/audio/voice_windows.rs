//! Windows capture through WASAPI with the Speech stream category.
//!
//! The stream category selects the driver's signal-processing mode. With `AudioCategory_Speech`
//! the driver and Windows apply the processing meant for speech recognition (on a laptop mic
//! array typically beamforming, noise suppression and AGC), as Windows' own dictation does.
//! The default category (what cpal uses) gets much less: on the dev machine's Realtek array, 2ch
//! 48 kHz with no beamforming or AGC, versus processed mono 16 kHz with Speech.

use std::sync::Arc;
use std::sync::mpsc::{self, TryRecvError};

use anyhow::{Context, Result};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Media::Audio::*;
use windows::Win32::Media::KernelStreaming::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::{GUID, HSTRING};

use super::capture::{CaptureShared, InputInfo, InputStream, OpenedInput, Processing};

const WAVE_FORMAT_IEEE_FLOAT: u16 = 3;
/// Shared-mode buffer length (100 ns units): 200 ms.
const BUFFER_DURATION: i64 = 2_000_000;

/// Effects worth telling the user about, in display order.
const EFFECTS: [(GUID, &str); 6] = [
    (AUDIO_EFFECT_TYPE_BEAMFORMING, "ビームフォーミング"),
    (
        AUDIO_EFFECT_TYPE_FAR_FIELD_BEAMFORMING,
        "遠距離ビームフォーミング",
    ),
    (AUDIO_EFFECT_TYPE_NOISE_SUPPRESSION, "ノイズ抑制"),
    (AUDIO_EFFECT_TYPE_DEEP_NOISE_SUPPRESSION, "AI ノイズ抑制"),
    (AUDIO_EFFECT_TYPE_AUTOMATIC_GAIN_CONTROL, "自動音量調整"),
    (AUDIO_EFFECT_TYPE_ACOUSTIC_ECHO_CANCELLATION, "エコー除去"),
];

struct WasapiInput {
    client: IAudioClient2,
    capture: IAudioCaptureClient,
    event: HANDLE,
    shared: Arc<CaptureShared>,
}

/// Opens `device_id` (cpal's `wasapi:<endpoint id>`; the default input when `None` or missing)
/// and starts a Speech-category stream delivering mono f32.
pub fn open(device_id: Option<&str>, shared: Arc<CaptureShared>) -> Result<OpenedInput> {
    // SAFETY: plain WASAPI calls on this thread; every pointer passed lives across its call.
    unsafe {
        // The capture thread is dedicated to this stream; COM stays initialized until it ends.
        CoInitializeEx(None, COINIT_MULTITHREADED)
            .ok()
            .context("COM を初期化できません")?;
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = find_device(&enumerator, device_id)?;
        let device_name = friendly_name(&device);

        let client: IAudioClient2 = device
            .Activate(CLSCTX_ALL, None)
            .context("マイクを開けません")?;
        let props = AudioClientProperties {
            cbSize: size_of::<AudioClientProperties>() as u32,
            bIsOffload: false.into(),
            eCategory: AudioCategory_Speech,
            Options: AUDCLNT_STREAMOPTIONS_NONE,
        };
        client
            .SetClientProperties(&props)
            .context("音声認識向けの録音を指定できません")?;

        // Keep the rate of the speech mode's own format (16 kHz on typical mic arrays) and let
        // the audio engine convert to mono f32.
        let mix = client.GetMixFormat()?;
        let rate = (*mix).nSamplesPerSec;
        CoTaskMemFree(Some(mix as _));
        let format = WAVEFORMATEX {
            wFormatTag: WAVE_FORMAT_IEEE_FLOAT,
            nChannels: 1,
            nSamplesPerSec: rate,
            nAvgBytesPerSec: rate * 4,
            nBlockAlign: 4,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER_DURATION,
                0,
                &format,
                None,
            )
            .context(
                "マイクを開けません。他のアプリが使用中か、OS で許可されていない可能性があります",
            )?;
        let event = CreateEventW(None, false, false, None)?;
        client.SetEventHandle(event)?;
        let capture: IAudioCaptureClient = client.GetService()?;
        let effects = active_effects(&client);
        client.Start().context("録音を開始できません")?;

        let info = InputInfo {
            sample_rate: rate,
            device_name,
            processing: Processing {
                voice: true,
                effects,
                note: None,
            },
        };
        let input = WasapiInput {
            client,
            capture,
            event,
            shared,
        };
        Ok((info, Box::new(input)))
    }
}

impl InputStream for WasapiInput {
    fn run(self: Box<Self>, stop: &mpsc::Receiver<()>) {
        while let Err(TryRecvError::Empty) = stop.try_recv() {
            // SAFETY: `event` is a live handle owned by this stream.
            unsafe { WaitForSingleObject(self.event, 50) };
            if let Err(e) = self.drain() {
                let message = if e.code() == AUDCLNT_E_DEVICE_INVALIDATED {
                    "マイクが使えなくなりました(取り外された可能性があります)".to_string()
                } else {
                    format!("録音中にエラーが起きました: {e}")
                };
                self.shared.fail(message);
                break;
            }
        }
        // SAFETY: the stream is no longer read; the handle is closed exactly once.
        unsafe {
            let _ = self.client.Stop();
            let _ = CloseHandle(self.event);
        }
    }
}

impl WasapiInput {
    /// Moves every packet the engine has ready into the shared buffer.
    fn drain(&self) -> windows::core::Result<()> {
        // SAFETY: GetBuffer hands out `frames` mono f32 samples valid until ReleaseBuffer.
        unsafe {
            while self.capture.GetNextPacketSize()? > 0 {
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                self.capture
                    .GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let n = frames as usize;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                    self.shared.push(std::iter::repeat_n(0.0, n));
                } else {
                    let samples = std::slice::from_raw_parts(data as *const f32, n);
                    self.shared.push(samples.iter().copied());
                }
                self.capture.ReleaseBuffer(frames)?;
            }
        }
        Ok(())
    }
}

/// The device the settings name, or the default input. A stored id that no longer exists (the
/// mic was unplugged) falls back to the default, as the cpal path does.
unsafe fn find_device(
    enumerator: &IMMDeviceEnumerator,
    device_id: Option<&str>,
) -> Result<IMMDevice> {
    if let Some(id) = device_id {
        match id.strip_prefix("wasapi:") {
            Some(endpoint) => match unsafe { enumerator.GetDevice(&HSTRING::from(endpoint)) } {
                Ok(device) => return Ok(device),
                Err(e) => log::warn!("input device {id} not found ({e}), falling back to default"),
            },
            None => log::warn!("input device {id} is not a WASAPI id, using the default"),
        }
    }
    unsafe { enumerator.GetDefaultAudioEndpoint(eCapture, eConsole) }
        .context("マイクが見つかりません。OS のサウンド設定で入力デバイスを確認してください")
}

unsafe fn friendly_name(device: &IMMDevice) -> String {
    unsafe { device.OpenPropertyStore(STGM_READ) }
        .and_then(|store| unsafe { store.GetValue(&PKEY_Device_FriendlyName) })
        .map(|v| v.to_string())
        .unwrap_or_else(|_| "(不明なデバイス)".into())
}

/// Labels of the voice effects active on the stream. Needs Windows 11 (IAudioEffectsManager);
/// on older Windows the list is empty.
unsafe fn active_effects(client: &IAudioClient2) -> Vec<String> {
    let Ok(manager) = (unsafe { client.GetService::<IAudioEffectsManager>() }) else {
        return Vec::new();
    };
    let mut list = std::ptr::null_mut();
    let mut count = 0u32;
    if unsafe { manager.GetAudioEffects(&mut list, &mut count) }.is_err() || list.is_null() {
        return Vec::new();
    }
    // SAFETY: GetAudioEffects returned `count` entries at `list`, freed below.
    let effects = unsafe { std::slice::from_raw_parts(list, count as usize) };
    let on: Vec<GUID> = effects
        .iter()
        .filter(|e| e.state == AUDIO_EFFECT_STATE_ON)
        .map(|e| e.id)
        .collect();
    unsafe { CoTaskMemFree(Some(list as _)) };
    EFFECTS
        .iter()
        .filter(|(id, _)| on.contains(id))
        .map(|(_, label)| label.to_string())
        .collect()
}
