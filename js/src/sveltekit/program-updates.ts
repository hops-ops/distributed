import { parseClientProgram, readProgramJson, stageClientProgram } from './program-assets.js';

export const PROGRAM_PATH = '/__distributed/program';
export type ProgramStamp = Readonly<{
	application: string;
	programId: string;
	contractId: string;
	sequence: number;
}>;

export function programStamp(value: unknown): ProgramStamp {
	const { application, programId, contractId, sequence } = value as ProgramStamp;
	if (typeof application !== 'string' || !/^[A-Za-z0-9._-]{1,128}$/.test(application) ||
		typeof programId !== 'string' || !/^[0-9a-f]{64}$/.test(programId) ||
		typeof contractId !== 'string' || !/^[0-9a-f]{64}$/.test(contractId) ||
		!Number.isSafeInteger(sequence) || sequence < 0) {
		throw new TypeError('Invalid Distributed program stamp');
	}
	return Object.freeze({ application, programId, contractId, sequence });
}

type Transition = {
	ready(): boolean;
	restore(active: ProgramStamp): Promise<boolean>;
	checkAttempt(target: ProgramStamp): void;
	capture(target: ProgramStamp): void;
};

/** The hint is advisory. Only the same-origin active pointer can select code. */
export function watchProgram(loaded: ProgramStamp, transition: Transition) {
	const controller = new AbortController();
	const { signal } = controller;
	let latest = loaded;
	let blocked = true;
	let refused = false;
	let checking = false;
	let dirty = false;
	let navigating = false;
	let retry = false;
	let staged: number | undefined;
	let failedSequence: number | undefined;
	let deferred = false;
	let nextPoll = 0;
	let failures = 0;
	let timer: ReturnType<typeof setTimeout>;
	const events = typeof EventSource === 'undefined' ? undefined : new EventSource(PROGRAM_PATH + '/events');

	async function read(path: string) {
		return readProgramJson(await fetch(PROGRAM_PATH + path, {
			cache: 'no-store', mode: 'same-origin', redirect: 'error',
			signal: AbortSignal.any([signal, AbortSignal.timeout(10_000)])
		}));
	}

	async function current() {
		const next = programStamp(await read(''));
		if (next.application !== loaded.application || next.sequence < latest.sequence ||
			(next.sequence === latest.sequence && (next.programId !== latest.programId || next.contractId !== latest.contractId)) ||
			(next.programId === loaded.programId && next.contractId !== loaded.contractId)) {
			throw new Error('Conflicting Distributed activation');
		}
		const superseded = latest.programId !== loaded.programId && next.sequence > latest.sequence;
		latest = next;
		nextPoll = Date.now() + 45_000 + Math.random() * 15_000;
		blocked = refused || next.contractId !== loaded.contractId;
		if (superseded) {
			// A retry and any associated player consent belong to one activation.
			retry = false;
			window.dispatchEvent(new Event('distributed:update-superseded'));
		}
		return next;
	}

	async function check(event?: Event) {
		if (signal.aborted || navigating) return;
		if (checking) {
			dirty = true;
			return;
		}
		clearTimeout(timer);
		checking = true;
		dirty = false;
		let delay: number | undefined;
		let phase = 'target';
		try {
			// The safe-point timer is local. A hint or a resume still checks
			// the pointer immediately, even in the middle of a match.
			const target = deferred && !event && !retry && Date.now() < nextPoll ? latest : await current();
			deferred = false;
			if (target.programId === loaded.programId) {
				phase = 'restore';
				if (await transition.restore(target)) delay = 1000;
				failures = 0;
				return;
			}
			if (!retry && target.sequence === failedSequence) return;
			// A game can defer both downloads and navigation outside a match.
			phase = 'defer';
			if (!transition.ready()) {
				deferred = true;
				delay = 2000;
				return;
			}
			phase = 'capture';
			if (!retry) transition.checkAttempt(target);
			retry = false;
			if (staged !== target.sequence) {
				phase = 'assets';
				const program = await parseClientProgram(await read('/assets'));
				if (program.programId !== target.programId || program.application !== loaded.application ||
					program.contractId !== target.contractId) throw new Error('Program changed during staging');
				await stageClientProgram(program, signal);
				staged = target.sequence;
			}
			phase = 'target';
			if ((await current()).sequence !== target.sequence || dirty) {
				dirty = true;
				return;
			}
			phase = 'capture';
			if (!transition.ready()) {
				deferred = true;
				delay = 2000;
				return;
			}
			signal.throwIfAborted();
			blocked = true;
			transition.capture(target);
			navigating = true;
			window.location.reload();
		} catch {
			if (signal.aborted) return;
			blocked = phase === 'target' || refused || latest.contractId !== loaded.contractId;
			if (phase === 'assets' || phase === 'capture') failedSequence = latest.sequence;
			retry = false;
			delay = Math.min(60_000, 1000 * 2 ** Math.min(++failures, 6)) + Math.random() * 500;
			window.dispatchEvent(new CustomEvent('distributed:update-failed', {
				detail: { phase, sequence: latest.sequence, blocked }
			}));
		} finally {
			checking = false;
			if (dirty) deferred = false;
			if (!signal.aborted && !navigating) timer = setTimeout(check, dirty ? 0 : delay ?? nextPoll - Date.now());
		}
	}

	events?.addEventListener('message', check);
	for (const name of ['online', 'pageshow', 'visibilitychange']) {
		window.addEventListener(name, check, { signal });
	}
	queueMicrotask(check);
	return {
		contractId: () => loaded.contractId,
		assertDispatchOpen() {
			if (blocked) throw new Error('Distributed client update required');
		},
		updateRequired() {
			blocked = refused = true;
			deferred = false;
			void check();
		},
		retryUpdate() {
			retry = true;
			void check();
		},
		destroy() {
			controller.abort();
			events?.close();
			clearTimeout(timer);
		}
	};
}
