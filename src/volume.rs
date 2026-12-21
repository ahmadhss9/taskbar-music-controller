use std::{
    cell::RefCell,
    ptr::null,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
            eRender,
        },
        System::Com::{CLSCTX_ALL, CoCreateInstance},
    },
    core::Result,
};

pub const FEEDBACK_MS: u32 = 1_200;
const FEEDBACK_TIME: Duration = Duration::from_millis(FEEDBACK_MS as u64);

#[derive(Default)]
struct Adjustment {
    endpoint: Option<IAudioEndpointVolume>,
    percent: Option<u8>,
    last_input: Option<Instant>,
    changed: Option<Instant>,
    remainder: f32,
}

thread_local! {
    static ADJUSTMENT: RefCell<Adjustment> = RefCell::new(Adjustment::default());
}

pub fn adjust(delta: f32) -> bool {
    ADJUSTMENT.with_borrow_mut(|state| {
        let now = Instant::now();
        if state
            .last_input
            .is_none_or(|last| now.duration_since(last) >= FEEDBACK_TIME)
        {
            *state = Adjustment::default();
        }
        state.last_input = Some(now);
        state.remainder += delta;
        let step = state.remainder.trunc();
        if step == 0.0 {
            return false;
        }
        state.remainder -= step;
        if state.endpoint.is_none() {
            state.endpoint = default_endpoint().ok();
        }
        let result = state
            .endpoint
            .as_ref()
            .and_then(|endpoint| change(endpoint, step).ok());
        if let Some(percent) = result {
            state.percent = Some(percent);
            state.changed = Some(now);
            true
        } else {
            state.endpoint = None;
            false
        }
    })
}

pub fn feedback() -> Option<u8> {
    ADJUSTMENT.with_borrow(|state| {
        state
            .changed
            .filter(|last| last.elapsed() < FEEDBACK_TIME)?;
        state.percent
    })
}

pub fn clear() {
    ADJUSTMENT.replace(Adjustment::default());
}

fn default_endpoint() -> Result<IAudioEndpointVolume> {
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        enumerator
            .GetDefaultAudioEndpoint(eRender, eMultimedia)?
            .Activate(CLSCTX_ALL, None)
    }
}

fn change(endpoint: &IAudioEndpointVolume, step: f32) -> Result<u8> {
    unsafe {
        let muted = endpoint.GetMute()?.as_bool();
        if muted && step < 0.0 {
            return Ok(0);
        }
        let current = if muted {
            0.0
        } else {
            endpoint.GetMasterVolumeLevelScalar()?
        };
        let level = (current + step / 100.0).clamp(0.0, 1.0);
        endpoint.SetMasterVolumeLevelScalar(level, null())?;
        if muted {
            endpoint.SetMute(false, null())?;
        }
        let actual = endpoint.GetMasterVolumeLevelScalar()?;
        Ok((actual * 100.0).round() as u8)
    }
}
