// Install in the page before the first audio gesture. Use a longer window
// for short one-shots so a busy renderer can still measure their output.
export function audioProbe(size = 1024) {
	const NativeContext = window.AudioContext;
	window.habitatAudio = [];
	// Tap the real post-volume audio signal through a silent parallel
	// analyser. The application still constructs its real worklet and
	// connects the original output normally.
	window.AudioContext = class extends NativeContext {
		constructor(...args) {
			super(...args);
			this.probe = { context: this };
			window.habitatAudio.push(this.probe);
		}
		createGain() {
			const gain = super.createGain();
			const analyser = super.createAnalyser();
			analyser.fftSize = size;
			const sink = super.createGain();
			sink.gain.value = 0;
			gain.connect(analyser);
			analyser.connect(sink).connect(this.destination);
			this.probe.analyser = analyser;
			this.probe.samples = new Float32Array(analyser.fftSize);
			return gain;
		}
	};
	window.habitatAudioRms = () => {
		const probe = window.habitatAudio.at(-1);
		if (!probe?.analyser) return 0;
		probe.analyser.getFloatTimeDomainData(probe.samples);
		return Math.sqrt(probe.samples.reduce((sum, sample) => sum + sample ** 2, 0) / probe.samples.length);
	};
}
