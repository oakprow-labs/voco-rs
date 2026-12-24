use std::sync::Arc;

use voco_audio::CAPTURE_SAMPLE_RATE;
use voco_core::{Capabilities, Error, Mid, Stt, Tts};
use voco_vad::{Endpointer, TurnEndDetector, Vad};

use crate::EngineOptions;

/// The stages, the detectors and the settings, which every kind of engine has.
pub(crate) struct Parts<V: Vad> {
    pub(crate) stt: Arc<dyn Stt>,
    pub(crate) mid: Arc<dyn Mid>,
    pub(crate) tts: Arc<dyn Tts>,
    pub(crate) endpointer: Endpointer<V>,
    pub(crate) detector: TurnEndDetector,
    pub(crate) frame_len: usize,
    pub(crate) options: EngineOptions,
}

impl<V: Vad> Parts<V> {
    pub(crate) fn new(
        stt: Arc<dyn Stt>,
        mid: Arc<dyn Mid>,
        tts: Arc<dyn Tts>,
        vad: V,
        options: EngineOptions,
    ) -> Result<Self, Error> {
        check(
            &stt.capabilities(),
            &mid.capabilities(),
            &tts.capabilities(),
        )?;
        if vad.sample_rate() != CAPTURE_SAMPLE_RATE {
            return Err(Error::Unsupported(format!(
                "the voice activity detector takes {} Hz, the capture is {CAPTURE_SAMPLE_RATE} Hz",
                vad.sample_rate()
            )));
        }
        options.validate()?;
        let frame_len = vad.frame_len();
        let endpointer = Endpointer::new(vad, options.endpointer.clone())
            .map_err(|e| Error::Unsupported(e.to_string()))?;
        let detector = TurnEndDetector::new(options.hold.clone())
            .map_err(|e| Error::Unsupported(e.to_string()))?;
        Ok(Self {
            stt,
            mid,
            tts,
            endpointer,
            detector,
            frame_len,
            options,
        })
    }
}

fn check(stt: &Capabilities, mid: &Capabilities, tts: &Capabilities) -> Result<(), Error> {
    let refuse = |text: &str| Err(Error::Unsupported(text.into()));
    if !(stt.takes_audio && stt.emits_text) {
        return refuse("the speech-to-text stage must take audio and emit text");
    }
    if !stt.sample_rates.is_empty() && !stt.sample_rates.contains(&CAPTURE_SAMPLE_RATE) {
        return refuse("the speech-to-text stage does not take the capture rate");
    }
    if !(mid.takes_text && mid.emits_text) || mid.takes_audio || mid.emits_audio {
        return refuse("the middle must be text in and text out");
    }
    if !(tts.takes_text && tts.emits_audio) {
        return refuse("the text-to-speech stage must take text and emit audio");
    }
    Ok(())
}
