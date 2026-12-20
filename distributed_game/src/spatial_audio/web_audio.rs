//! Browser HRTF engine: sync a [`ListenerTransform`] onto `AudioListener`
//! and keep one `PannerNode` + `GainNode` (+ optional occlusion
//! `BiquadFilterNode`) per emitter.
//!
//! Compiled only for `wasm32` with the `web-audio` feature. Native hosts
//! and celld zone workers never pull `web-sys` audio bindings.

use std::collections::HashMap;

use wasm_bindgen::JsCast;
use wasm_bindgen::JsValue;
use web_sys::{
    AudioBuffer, AudioBufferSourceNode, AudioContext, AudioNode, AudioScheduledSourceNode,
    BiquadFilterNode, BiquadFilterType, DistanceModelType, GainNode, MediaStream,
    MediaStreamAudioSourceNode, PannerNode, PanningModelType,
};

use super::{
    DistanceModel, EmitterKind, ListenerTransform, SpatialAudioScene, SpatialEmitter, SpatialFrame,
};

/// Why the Web Audio graph refused an operation.
#[derive(Debug)]
pub enum WebAudioError {
    /// `web-sys` / JS exception, stringified.
    Js(String),
    /// Emitter id is not in the engine.
    UnknownEmitter(String),
    /// Voice emitters need a `MediaStream`; SFX emitters need an `AudioBuffer`.
    WrongSourceKind,
}

impl std::fmt::Display for WebAudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Js(msg) => write!(f, "web audio: {msg}"),
            Self::UnknownEmitter(id) => write!(f, "unknown emitter `{id}`"),
            Self::WrongSourceKind => f.write_str("emitter source does not match EmitterKind"),
        }
    }
}

impl std::error::Error for WebAudioError {}

fn js_err(value: JsValue) -> WebAudioError {
    WebAudioError::Js(format!("{value:?}"))
}

struct EmitterNodes {
    kind: EmitterKind,
    panner: PannerNode,
    gain: GainNode,
    filter: Option<BiquadFilterNode>,
    media_source: Option<MediaStreamAudioSourceNode>,
    buffer_source: Option<AudioBufferSourceNode>,
}

/// HRTF spatializer bound to one `AudioContext`.
pub struct WebAudioSpatialEngine {
    context: AudioContext,
    emitters: HashMap<String, EmitterNodes>,
}

impl WebAudioSpatialEngine {
    /// Bind to an existing context (the page owns resume / autoplay).
    pub fn new(context: AudioContext) -> Self {
        Self {
            context,
            emitters: HashMap::new(),
        }
    }

    /// The context this engine writes into.
    pub fn context(&self) -> &AudioContext {
        &self.context
    }

    /// Push `listener` onto the context's `AudioListener`.
    pub fn sync_listener(&self, listener: ListenerTransform) -> Result<(), WebAudioError> {
        let audio = self.context.listener();
        audio.set_position(
            f64::from(listener.position[0]),
            f64::from(listener.position[1]),
            f64::from(listener.position[2]),
        );
        audio.set_orientation(
            f64::from(listener.forward[0]),
            f64::from(listener.forward[1]),
            f64::from(listener.forward[2]),
            f64::from(listener.up[0]),
            f64::from(listener.up[1]),
            f64::from(listener.up[2]),
        );
        audio.set_velocity(
            f64::from(listener.velocity[0]),
            f64::from(listener.velocity[1]),
            f64::from(listener.velocity[2]),
        );
        Ok(())
    }

    /// Attach a WebRTC `MediaStream` as a `VoiceTrack` emitter.
    pub fn attach_voice_stream(
        &mut self,
        emitter: &SpatialEmitter,
        stream: &MediaStream,
    ) -> Result<(), WebAudioError> {
        if emitter.kind != EmitterKind::VoiceTrack {
            return Err(WebAudioError::WrongSourceKind);
        }
        self.detach(&emitter.emitter_id);
        let source = self
            .context
            .create_media_stream_source(stream)
            .map_err(js_err)?;
        let nodes = self.build_graph(emitter)?;
        connect(source.unchecked_ref(), nodes.panner.unchecked_ref())?;
        self.emitters.insert(
            emitter.emitter_id.clone(),
            EmitterNodes {
                media_source: Some(source),
                buffer_source: None,
                ..nodes
            },
        );
        Ok(())
    }

    /// Attach a decoded buffer as a world SFX / ambient emitter and start it.
    pub fn attach_buffer(
        &mut self,
        emitter: &SpatialEmitter,
        buffer: &AudioBuffer,
        looping: bool,
    ) -> Result<(), WebAudioError> {
        if emitter.kind == EmitterKind::VoiceTrack {
            return Err(WebAudioError::WrongSourceKind);
        }
        self.detach(&emitter.emitter_id);
        let source = self.context.create_buffer_source().map_err(js_err)?;
        source.set_buffer(Some(buffer));
        source.set_loop(looping);
        let nodes = self.build_graph(emitter)?;
        connect(source.unchecked_ref(), nodes.panner.unchecked_ref())?;
        source.start().map_err(js_err)?;
        self.emitters.insert(
            emitter.emitter_id.clone(),
            EmitterNodes {
                media_source: None,
                buffer_source: Some(source),
                ..nodes
            },
        );
        Ok(())
    }

    /// Apply a [`SpatialFrame`] (typically from [`SpatialAudioScene::evaluate`])
    /// onto every attached emitter that appears in the frame.
    ///
    /// The `PannerNode` owns distance and cone attenuation. The `GainNode`
    /// receives [`SpatialEmitterFrame::source_gain`] only, so the browser
    /// graph matches the host-tested scene model instead of attenuating twice.
    pub fn apply_frame(&self, frame: &SpatialFrame) -> Result<(), WebAudioError> {
        self.sync_listener(frame.listener)?;
        for item in &frame.emitters {
            let Some(nodes) = self.emitters.get(&item.emitter_id) else {
                continue;
            };
            nodes.gain.gain().set_value(item.source_gain);
            if let Some(filter) = &nodes.filter {
                if item.occlusion_lowpass_hz > 0.0 {
                    filter.frequency().set_value(item.occlusion_lowpass_hz);
                }
            }
        }
        Ok(())
    }

    /// Move / retune an already-attached emitter from the scene model.
    pub fn sync_emitter(&self, emitter: &SpatialEmitter) -> Result<(), WebAudioError> {
        let nodes = self
            .emitters
            .get(&emitter.emitter_id)
            .ok_or_else(|| WebAudioError::UnknownEmitter(emitter.emitter_id.clone()))?;
        nodes.panner.position_x().set_value(emitter.position[0]);
        nodes.panner.position_y().set_value(emitter.position[1]);
        nodes.panner.position_z().set_value(emitter.position[2]);
        nodes
            .panner
            .orientation_x()
            .set_value(emitter.orientation[0]);
        nodes
            .panner
            .orientation_y()
            .set_value(emitter.orientation[1]);
        nodes
            .panner
            .orientation_z()
            .set_value(emitter.orientation[2]);
        nodes
            .panner
            .set_ref_distance(f64::from(emitter.ref_distance));
        nodes
            .panner
            .set_max_distance(f64::from(emitter.max_distance.max(emitter.ref_distance)));
        nodes
            .panner
            .set_rolloff_factor(f64::from(emitter.rolloff_factor));
        nodes
            .panner
            .set_cone_inner_angle(f64::from(emitter.cone_inner_angle_deg));
        nodes
            .panner
            .set_cone_outer_angle(f64::from(emitter.cone_outer_angle_deg));
        nodes
            .panner
            .set_cone_outer_gain(f64::from(emitter.cone_outer_gain));
        nodes
            .panner
            .set_distance_model(distance_model(emitter.distance_model));
        let _ = nodes.kind;
        Ok(())
    }

    /// Evaluate `scene` and push listener + emitter poses / gains.
    pub fn sync_scene(&self, scene: &SpatialAudioScene) -> Result<SpatialFrame, WebAudioError> {
        let frame = scene.evaluate();
        self.sync_listener(frame.listener)?;
        for emitter in scene.emitters() {
            if self.emitters.contains_key(&emitter.emitter_id) {
                self.sync_emitter(emitter)?;
            }
        }
        self.apply_frame(&frame)?;
        Ok(frame)
    }

    /// Disconnect and drop an emitter.
    pub fn detach(&mut self, emitter_id: &str) {
        if let Some(nodes) = self.emitters.remove(emitter_id) {
            if let Some(source) = nodes.media_source {
                let _ = source.disconnect();
            }
            if let Some(source) = nodes.buffer_source {
                if let Some(scheduled) = source.dyn_ref::<AudioScheduledSourceNode>() {
                    let _ = scheduled.stop();
                }
                let _ = source.disconnect();
            }
            let _ = nodes.panner.disconnect();
            if let Some(filter) = nodes.filter {
                let _ = filter.disconnect();
            }
            let _ = nodes.gain.disconnect();
        }
    }

    fn build_graph(&self, emitter: &SpatialEmitter) -> Result<EmitterNodes, WebAudioError> {
        let panner = self.context.create_panner().map_err(js_err)?;
        panner.set_panning_model(PanningModelType::Hrtf);
        panner.set_distance_model(distance_model(emitter.distance_model));
        panner.set_ref_distance(f64::from(emitter.ref_distance));
        panner.set_max_distance(f64::from(emitter.max_distance.max(emitter.ref_distance)));
        panner.set_rolloff_factor(f64::from(emitter.rolloff_factor));
        panner.set_cone_inner_angle(f64::from(emitter.cone_inner_angle_deg));
        panner.set_cone_outer_angle(f64::from(emitter.cone_outer_angle_deg));
        panner.set_cone_outer_gain(f64::from(emitter.cone_outer_gain));

        let gain = self.context.create_gain().map_err(js_err)?;
        gain.gain()
            .set_value(super::web_audio_gain_node_value(emitter));

        let filter = if emitter.occlusion_lowpass_hz > 0.0 {
            let filter = self.context.create_biquad_filter().map_err(js_err)?;
            filter.set_type(BiquadFilterType::Lowpass);
            filter.frequency().set_value(emitter.occlusion_lowpass_hz);
            connect(panner.unchecked_ref(), filter.unchecked_ref())?;
            connect(filter.unchecked_ref(), gain.unchecked_ref())?;
            Some(filter)
        } else {
            connect(panner.unchecked_ref(), gain.unchecked_ref())?;
            None
        };
        connect(
            gain.unchecked_ref(),
            self.context.destination().unchecked_ref(),
        )?;
        Ok(EmitterNodes {
            kind: emitter.kind,
            panner,
            gain,
            filter,
            media_source: None,
            buffer_source: None,
        })
    }
}

fn connect(from: &AudioNode, to: &AudioNode) -> Result<(), WebAudioError> {
    from.connect_with_audio_node(to).map_err(js_err)?;
    Ok(())
}

fn distance_model(model: DistanceModel) -> DistanceModelType {
    match model {
        DistanceModel::Linear => DistanceModelType::Linear,
        DistanceModel::Inverse => DistanceModelType::Inverse,
        DistanceModel::Exponential => DistanceModelType::Exponential,
    }
}
