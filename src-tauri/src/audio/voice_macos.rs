//! macOS capture through AVAudioEngine with voice processing.
//!
//! Voice processing puts Apple's voice-processing I/O unit (echo cancellation, noise
//! suppression, automatic gain control) in front of the input, as FaceTime and dictation use.
//! It ducks other apps' audio while it runs; on macOS 14+ the ducking is set to the minimum.
//!
//! Not verified on real hardware yet (no Mac in development): see STATUS.md.

use std::ffi::c_void;
use std::ptr::NonNull;
use std::sync::Arc;
use std::sync::mpsc;

use anyhow::{Context, Result, anyhow, bail};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2_audio_toolbox::{
    AudioUnitSetProperty, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global,
};
use objc2_avf_audio::{
    AVAudioEngine, AVAudioPCMBuffer, AVAudioTime,
    AVAudioVoiceProcessingOtherAudioDuckingConfiguration,
    AVAudioVoiceProcessingOtherAudioDuckingLevel,
};
use objc2_core_audio::{
    AudioObjectGetPropertyData, AudioObjectID, AudioObjectPropertyAddress,
    kAudioHardwarePropertyTranslateUIDToDevice, kAudioObjectPropertyElementMain,
    kAudioObjectPropertyScopeGlobal, kAudioObjectSystemObject,
};
use objc2_core_foundation::CFString;

use super::capture::{
    CaptureShared, InputInfo, InputStream, OpenedInput, Processing, device_display_name,
};

/// Frames per tap callback (about 85 ms at 48 kHz).
const TAP_FRAMES: u32 = 4096;

struct VoiceInput {
    engine: Retained<AVAudioEngine>,
}

impl InputStream for VoiceInput {
    fn run(self: Box<Self>, stop: &mpsc::Receiver<()>) {
        let _ = stop.recv();
        // SAFETY: the engine was started on this thread and is stopped once.
        unsafe {
            self.engine.inputNode().removeTapOnBus(0);
            self.engine.stop();
        }
    }
}

/// Opens `device_id` (cpal's `coreaudio:<UID>`; the default input when `None`) with voice
/// processing and starts recording the processed mono voice.
pub fn open(device_id: Option<&str>, shared: Arc<CaptureShared>) -> Result<OpenedInput> {
    // SAFETY: AVAudioEngine is created, configured and started on this thread only.
    let engine = unsafe { AVAudioEngine::new() };
    let input = unsafe { engine.inputNode() };

    unsafe { input.setVoiceProcessingEnabled_error(true) }
        .map_err(|e| anyhow!("音声処理を有効にできません: {}", e.localizedDescription()))?;
    // Choose the device after enabling voice processing: enabling it swaps the node's unit.
    if let Some(uid) = device_id.and_then(|id| id.strip_prefix("coreaudio:")) {
        let device = device_for_uid(uid)?;
        // SAFETY: the unit belongs to `input`, alive for this call; `device` outlives it.
        let status = unsafe {
            AudioUnitSetProperty(
                input.audioUnit(),
                kAudioOutputUnitProperty_CurrentDevice,
                kAudioUnitScope_Global,
                0,
                (&device as *const AudioObjectID).cast::<c_void>(),
                size_of::<AudioObjectID>() as u32,
            )
        };
        if status != 0 {
            bail!("マイクを切り替えられません(OSStatus {status})");
        }
    }

    if objc2::available!(macos = 14.0) {
        let ducking = AVAudioVoiceProcessingOtherAudioDuckingConfiguration {
            enableAdvancedDucking: false.into(),
            duckingLevel: AVAudioVoiceProcessingOtherAudioDuckingLevel::Min,
        };
        unsafe { input.setVoiceProcessingOtherAudioDuckingConfiguration(ducking) };
    }
    let agc = unsafe { input.isVoiceProcessingAGCEnabled() };

    let format = unsafe { input.outputFormatForBus(0) };
    let sample_rate = unsafe { format.sampleRate() } as u32;
    if sample_rate == 0 {
        bail!("マイクの形式を取得できません");
    }
    let tap = RcBlock::new(
        move |buffer: NonNull<AVAudioPCMBuffer>, _when: NonNull<AVAudioTime>| {
            on_tap(&shared, buffer)
        },
    );
    unsafe {
        input.installTapOnBus_bufferSize_format_block(
            0,
            TAP_FRAMES,
            Some(&format),
            RcBlock::as_ptr(&tap),
        );
        engine.prepare();
    }
    unsafe { engine.startAndReturnError() }
        .map_err(|e| anyhow!("録音を開始できません: {}", e.localizedDescription()))
        .context("マイクの使用が OS で許可されていない可能性があります")?;

    let mut effects = vec!["エコー除去".to_string(), "ノイズ抑制".to_string()];
    if agc {
        effects.push("自動音量調整".into());
    }
    let info = InputInfo {
        sample_rate,
        device_name: device_display_name(device_id),
        processing: Processing {
            voice: true,
            effects,
            note: None,
        },
    };
    Ok((info, Box::new(VoiceInput { engine })))
}

/// Copies one tap buffer into the shared samples. Voice processing delivers the processed voice
/// in the first channel, so only that one is kept.
fn on_tap(shared: &CaptureShared, buffer: NonNull<AVAudioPCMBuffer>) {
    // SAFETY: the engine passes a valid float PCM buffer for the duration of the callback.
    unsafe {
        let buffer = buffer.as_ref();
        let frames = buffer.frameLength() as usize;
        let channels = buffer.floatChannelData();
        if channels.is_null() || frames == 0 {
            return;
        }
        let first = (*channels).as_ptr();
        shared.push(std::slice::from_raw_parts(first, frames).iter().copied());
    }
}

/// Core Audio device id for a device UID (what cpal's `coreaudio:` ids carry).
fn device_for_uid(uid: &str) -> Result<AudioObjectID> {
    let uid = CFString::from_str(uid);
    let uid_ref: *const CFString = &*uid;
    let address = AudioObjectPropertyAddress {
        mSelector: kAudioHardwarePropertyTranslateUIDToDevice,
        mScope: kAudioObjectPropertyScopeGlobal,
        mElement: kAudioObjectPropertyElementMain,
    };
    let mut device: AudioObjectID = 0;
    let mut size = size_of::<AudioObjectID>() as u32;
    // SAFETY: all pointers refer to locals that outlive the call; sizes match their types.
    let status = unsafe {
        AudioObjectGetPropertyData(
            kAudioObjectSystemObject as AudioObjectID,
            NonNull::from(&address),
            size_of::<*const CFString>() as u32,
            (&uid_ref as *const *const CFString).cast::<c_void>(),
            NonNull::from(&mut size),
            NonNull::from(&mut device).cast::<c_void>(),
        )
    };
    if status != 0 || device == 0 {
        bail!("マイクが見つかりません(OSStatus {status})");
    }
    Ok(device)
}
