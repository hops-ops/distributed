// AudioWorklet glue only. All sample generation and mixing live in Rust.
class HabitatSoundProcessor extends AudioWorkletProcessor {
  constructor(options) {
    super();
    this.guest = null;
    this.pendingFrame = null;
    this.stopped = false;
    this.port.onmessage = ({ data }) => {
      if (data?.type === 'stop') {
        this.stopped = true;
        this.pendingFrame = null;
      } else if (data?.type === 'companion' && !this.stopped) {
        this.guest?.audio_companion?.(data.kind, data.action);
      } else if (data?.type === 'greeting' && !this.stopped) {
        this.guest?.audio_greeting?.(data.kind);
      } else if (data?.type === 'blast' && !this.stopped) {
        this.guest?.audio_blast?.(data.distance, data.pan);
      } else if (data?.type === 'cue' && !this.stopped && this.guest) {
        this.guest.audio_cue(data.id, data.kind, data.level, data.pan,
          data.metres, data.enclosure, data.blocked ? 1 : 0, data.rear ?? 0);
      } else if (data?.type === 'space' && !this.stopped && this.guest) {
        this.guest.audio_space(data.left, data.right, data.roof);
      } else if (data?.type === 'listener' && !this.stopped && this.guest) {
        this.guest.audio_listener(data.wounded, data.suppressed, data.volume);
      } else if (data?.type === 'frame' && data.values instanceof Float32Array) {
        // Apply one-shot strikes and footfalls as messages arrive, even if more than
        // one control frame reaches the worklet before its next quantum.
        if (this.guest) this.applyFrame(data.values);
        else this.pendingFrame = data.values;
      }
    };
    // A worklet cannot rely on fetch being present in its global scope. The
    // controller transfers the downloaded bytes; instantiation, initialization
    // and every DSP call take place here on the audio thread.
    WebAssembly.instantiate(options.processorOptions.wasmBytes, {})
      .then(({ instance }) => {
        if (this.stopped) return;
        const guest = instance.exports;
        if (!guest.audio_cue || !guest.audio_listener || !guest.audio_space) {
          throw new Error('Outdated Mob Pit audio guest. Reload the page.');
        }
        if (options.processorOptions.airfield) guest.audio_flight_init(Math.round(sampleRate));
        else guest.audio_init(Math.round(sampleRate), 0xC0FFEE);
        this.frameLength = guest.audio_frame_len();
        if (this.frameLength !== options.processorOptions.frameLength) {
          throw new Error('Audio controls and mixer versions differ. Reload the page.');
        }
        this.maxFrames = guest.audio_max_frames();
        this.guest = guest;
        if (this.pendingFrame) {
          this.applyFrame(this.pendingFrame);
          this.pendingFrame = null;
        }
        this.port.postMessage({ type: 'ready' });
      })
      .catch((error) => {
        this.port.postMessage({ type: 'error', message: String(error) });
        this.stopped = true;
      });
  }

  applyFrame(frame) {
    const guest = this.guest;
    if (frame.length !== this.frameLength) return;
    new Float32Array(guest.memory.buffer, guest.audio_frame_ptr(), this.frameLength).set(frame);
    guest.audio_update();
  }

  process(_inputs, outputs) {
    const channels = outputs[0] ?? [];
    if (this.stopped) {
      for (const channel of channels) channel.fill(0);
      return false;
    }
    const guest = this.guest;
    if (!guest || channels.length < 2) {
      for (const channel of channels) channel.fill(0);
      return true;
    }
    // Web Audio currently supplies 128-sample quanta, but the specification
    // allows other sizes. Split any larger quantum into bounded guest calls.
    // Reacquire memory views after synthesis in case a new voice grew memory.
    const [left, right] = channels;
    for (let cursor = 0; cursor < left.length;) {
      const frames = guest.audio_render(Math.min(this.maxFrames, left.length - cursor));
      if (!frames) {
        left.fill(0, cursor);
        right.fill(0, cursor);
        break;
      }
      left.set(new Float32Array(guest.memory.buffer, guest.audio_left_ptr(), frames), cursor);
      right.set(new Float32Array(guest.memory.buffer, guest.audio_right_ptr(), frames), cursor);
      cursor += frames;
    }
    return true;
  }
}

registerProcessor('mobpit-habitat-sound', HabitatSoundProcessor);
