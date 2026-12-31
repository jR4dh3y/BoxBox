/** What Settings → Search writes for each state, in the words of the user guide. */
import type { DataKind, IndexedFolder } from '#lib/api/catalog.js';
import type { Provider, ProcessingLimit, ProcessingStatus } from '#lib/api/processing.js';
import { formatFileSize } from '#lib/utils/format.js';

export type Tone = 'success' | 'info' | 'muted' | 'danger' | 'warning';

export interface Word {
	text: string;
	tone: Tone;
}

const number = (value: number) => value.toLocaleString('en-US');

/** How far a folder's reading has come, while there is a count to measure it by. */
function progress(folder: IndexedFolder): number | null {
	if (folder.files === 0 || folder.pending === 0) return null;
	return Math.min(99, Math.floor(((folder.files - folder.pending) / folder.files) * 100));
}

/** A folder's state in one word or two, written in its colour. */
export function folderWord(folder: IndexedFolder): Word {
	switch (folder.state.kind) {
		case 'unavailable':
			return { text: 'Unavailable', tone: 'danger' };
		case 'paused':
			return { text: 'Paused', tone: 'muted' };
		case 'indexing': {
			const done = progress(folder);
			return { text: done === null ? 'Indexing' : `Indexing, ${done}%`, tone: 'info' };
		}
		case 'ready': {
			// Names are in; contents are still being read.
			const done = folder.readContents ? progress(folder) : null;
			if (done !== null) return { text: `Indexing, ${done}%`, tone: 'info' };
			return folder.watch.kind === 'live'
				? { text: 'Live', tone: 'success' }
				: { text: `Checked every ${folder.watch.everyMinutes} min`, tone: 'muted' };
		}
	}
}

/** The line under a folder's name: where it is and what it holds, or why it cannot be read. */
export function folderLine(folder: IndexedFolder): string {
	if (folder.state.kind === 'unavailable' && folder.state.reason)
		return `${folder.path}. ${folder.state.reason}`;
	const files = folder.files === 1 ? '1 file' : `${number(folder.files)} files`;
	return `${folder.path}, ${files}`;
}

/** Why a folder is checked on a timer instead of followed as it changes. */
export function watchLine(folder: IndexedFolder): string {
	if (folder.watch.kind === 'live') return 'Changes are noticed at once';
	const every = `Checked every ${folder.watch.everyMinutes} min`;
	switch (folder.watch.reason) {
		case 'network':
			return `${every}, as other machines write to it`;
		case 'limit':
			return `${every}, as the system watches no more folders`;
		case 'unsupported':
			return `${every}, as this system cannot watch folders`;
	}
}

export const PROVIDER_OPTIONS: readonly { value: Provider; label: string }[] = [
	{ value: 'off', label: 'Off' },
	{ value: 'ollama', label: 'Ollama' },
	{ value: 'openai', label: 'OpenAI-compatible server' },
	{ value: 'gemini', label: 'Gemini API' }
];

export function providerName(provider: Provider): string {
	return PROVIDER_OPTIONS.find((option) => option.value === provider)?.label ?? provider;
}

/** Where data goes, as the guide names the three places. */
export function destinationWord(status: ProcessingStatus): Word {
	const destination = status.destination;
	if (!destination) return { text: 'Nowhere', tone: 'muted' };
	switch (destination.kind) {
		case 'this-server':
			return { text: 'This server', tone: 'muted' };
		case 'local-network':
			return { text: `Your network, ${destination.host}`, tone: 'muted' };
		case 'internet':
			return { text: `The internet, ${destination.host}`, tone: 'warning' };
	}
}

export function processingWord(status: ProcessingStatus): Word {
	const state = status.state;
	switch (state.kind) {
		case 'off':
			return { text: 'Off', tone: 'muted' };
		case 'idle':
			return { text: 'Ready', tone: 'success' };
		case 'working':
			return {
				text: state.waiting > 0 ? `Working, ${number(state.waiting)} waiting` : 'Working',
				tone: 'info'
			};
		case 'paused':
			return { text: 'Paused', tone: 'muted' };
		case 'limit':
			return { text: 'Monthly limit reached', tone: 'warning' };
		case 'unreachable':
			return { text: 'Not answering', tone: 'danger' };
		case 'key-missing':
			return { text: 'API key missing', tone: 'danger' };
	}
}

export const KIND_NAMES: Readonly<Record<DataKind, string>> = {
	text: 'Text',
	photos: 'Photos',
	scans: 'Scans',
	audio: 'Audio',
	video: 'Video'
};

/** `photos` and `scans` as "Photos and scans". */
export function kindsText(kinds: readonly DataKind[]): string {
	const names = kinds.map((kind, index) =>
		index === 0 ? KIND_NAMES[kind] : KIND_NAMES[kind].toLowerCase()
	);
	if (names.length <= 1) return names[0] ?? 'Nothing';
	return `${names.slice(0, -1).join(', ')} and ${names.at(-1)}`;
}

/** This month's use against the limit, such as "12,400 of 50,000 requests". */
export function usageLines(status: ProcessingStatus): string[] {
	const { usage, limit } = status;
	const of = (used: number, cap: number, unit: string) =>
		cap > 0 ? `${number(used)} of ${number(cap)} ${unit}` : `${number(used)} ${unit}`;
	return [
		of(usage.requests, limit.requests, 'requests'),
		of(usage.tokens, limit.tokens, 'tokens'),
		`${formatFileSize(usage.bytesSent)} sent`
	];
}

/** A typed limit: a whole number from 0, or null while the field holds something else. */
export function parseLimit(text: string): number | null {
	const trimmed = text.trim().replaceAll(',', '');
	if (trimmed === '') return 0;
	if (!/^\d+$/.test(trimmed)) return null;
	const value = Number(trimmed);
	return Number.isSafeInteger(value) ? value : null;
}

export function sameLimit(a: ProcessingLimit, b: ProcessingLimit): boolean {
	return a.requests === b.requests && a.tokens === b.tokens;
}
