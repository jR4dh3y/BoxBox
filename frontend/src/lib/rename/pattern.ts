/**
 * The naming engine of bulk rename: a pattern of literal text and tokens gives each item its new
 * name. Find and replace and Case change the name before its extension, wherever they sit.
 */
import { basenameEnd } from '#lib/browse/names.js';

export type DateSource = 'taken' | 'modified';

/** Formats without `:` and `/`, which names cannot always hold. */
export const DATE_FORMATS = [
	'YYYY-MM-DD',
	'YYYYMMDD',
	'YYYY-MM-DD HH.mm',
	'YYYY-MM',
	'DD-MM-YYYY'
] as const;
export type DateFormat = (typeof DATE_FORMATS)[number];

export type CaseMode = 'lower' | 'upper' | 'title' | 'sentence';
export const CASE_MODES: readonly { value: CaseMode; label: string }[] = [
	{ value: 'lower', label: 'lowercase' },
	{ value: 'upper', label: 'UPPERCASE' },
	{ value: 'title', label: 'Title Case' },
	{ value: 'sentence', label: 'Sentence case' }
];

export type Token =
	| { kind: 'number'; start: number; step: number; digits: number }
	| { kind: 'date'; source: DateSource; format: DateFormat }
	/** The old name without its extension. */
	| { kind: 'name' }
	/** The old extension with its dot, or nothing. */
	| { kind: 'extension' }
	| { kind: 'replace'; find: string; replace: string; regex: boolean }
	| { kind: 'case'; mode: CaseMode };

export type Part = { kind: 'text'; text: string } | Token;

/** Literal text and tokens, in the order the field shows them. */
export type Pattern = readonly Part[];

/** What the engine needs of an item. */
export interface NamedItem {
	name: string;
	isDir: boolean;
	/** An instant with its zone, as listings give it. */
	modTime: string;
	/** Local wall-clock times without a zone, as the catalog gives them. */
	takenAt?: string;
	date?: string;
}

export const DEFAULT_PATTERN: Pattern = [{ kind: 'name' }, { kind: 'extension' }];

export function splitName(name: string, isDir: boolean): { base: string; extension: string } {
	const end = basenameEnd(name, isDir);
	return { base: name.slice(0, end), extension: name.slice(end) };
}

interface Clock {
	year: number;
	month: number;
	day: number;
	hour: number;
	minute: number;
}

const LOCAL_TIME = /^(\d{4})-(\d{2})-(\d{2})(?:[T ](\d{2}):(\d{2}))?/;

/** A local wall-clock time read as written; an instant read in this browser's zone. */
function clock(value: string, floating: boolean): Clock | null {
	if (floating) {
		const parts = LOCAL_TIME.exec(value);
		if (!parts) return null;
		const [, year, month, day, hour = '0', minute = '0'] = parts;
		return {
			year: Number(year),
			month: Number(month),
			day: Number(day),
			hour: Number(hour),
			minute: Number(minute)
		};
	}
	const date = new Date(value);
	if (Number.isNaN(date.getTime())) return null;
	return {
		year: date.getFullYear(),
		month: date.getMonth() + 1,
		day: date.getDate(),
		hour: date.getHours(),
		minute: date.getMinutes()
	};
}

/** The capture time, else the catalog's date, else the modified time. */
export function itemClock(item: NamedItem, source: DateSource): Clock | null {
	if (source === 'taken') {
		const floating = item.takenAt ?? item.date;
		if (floating) return clock(floating, true);
	}
	return clock(item.modTime, false);
}

const pad = (value: number, digits = 2) => String(value).padStart(digits, '0');

export function formatClock(time: Clock, format: DateFormat): string {
	const day = `${time.year}-${pad(time.month)}-${pad(time.day)}`;
	switch (format) {
		case 'YYYY-MM-DD':
			return day;
		case 'YYYYMMDD':
			return `${time.year}${pad(time.month)}${pad(time.day)}`;
		case 'YYYY-MM-DD HH.mm':
			return `${day} ${pad(time.hour)}.${pad(time.minute)}`;
		case 'YYYY-MM':
			return `${time.year}-${pad(time.month)}`;
		case 'DD-MM-YYYY':
			return `${pad(time.day)}-${pad(time.month)}-${time.year}`;
	}
}

export function formatNumber(token: Extract<Token, { kind: 'number' }>, index: number): string {
	const value = token.start + index * token.step;
	const digits = pad(Math.abs(value), Math.max(1, token.digits));
	return value < 0 ? `-${digits}` : digits;
}

function changeCase(text: string, mode: CaseMode): string {
	switch (mode) {
		case 'lower':
			return text.toLocaleLowerCase();
		case 'upper':
			return text.toLocaleUpperCase();
		case 'title':
			return text
				.toLocaleLowerCase()
				.replace(
					/(^|[\s_\-.([])(\p{L})/gu,
					(_, before: string, letter: string) => before + letter.toLocaleUpperCase()
				);
		case 'sentence': {
			const lower = text.toLocaleLowerCase();
			return lower.replace(/\p{L}/u, (letter) => letter.toLocaleUpperCase());
		}
	}
}

/** Why the pattern cannot name anything, such as a regular expression that does not compile. */
export function patternProblem(pattern: Pattern): string | null {
	for (const part of pattern) {
		if (part.kind !== 'replace' || !part.regex || part.find === '') continue;
		try {
			new RegExp(part.find, 'gu');
		} catch {
			return `“${part.find}” is not a valid regular expression.`;
		}
	}
	return null;
}

function replace(text: string, rule: Extract<Token, { kind: 'replace' }>): string {
	if (rule.find === '') return text;
	if (rule.regex) return text.replace(new RegExp(rule.find, 'gu'), rule.replace);
	return text.split(rule.find).join(rule.replace);
}

/**
 * The new name of `item`, the `index`th of the items renamed. The pattern must have no
 * `patternProblem`.
 */
export function renderName(pattern: Pattern, item: NamedItem, index: number): string {
	const { base, extension } = splitName(item.name, item.isDir);
	let head = '';
	let tail = '';
	let afterExtension = false;
	const rules: Extract<Token, { kind: 'replace' | 'case' }>[] = [];
	for (const part of pattern) {
		let text: string;
		switch (part.kind) {
			case 'text':
				text = part.text;
				break;
			case 'number':
				text = formatNumber(part, index);
				break;
			case 'date': {
				const time = itemClock(item, part.source);
				text = time ? formatClock(time, part.format) : '';
				break;
			}
			case 'name':
				text = base;
				break;
			case 'extension':
				afterExtension = true;
				tail += extension;
				continue;
			case 'replace':
			case 'case':
				rules.push(part);
				continue;
		}
		if (afterExtension) tail += text;
		else head += text;
	}
	for (const rule of rules)
		head = rule.kind === 'replace' ? replace(head, rule) : changeCase(head, rule.mode);
	return head + tail;
}

/** What a token's chip reads, shown with the first item's value where it has one. */
export function tokenLabel(token: Token, sample: NamedItem | undefined): string {
	switch (token.kind) {
		case 'number':
			return `Number ${formatNumber(token, 0)}`;
		case 'date': {
			const time = sample ? itemClock(sample, token.source) : null;
			const label = token.source === 'taken' ? 'Taken' : 'Modified';
			return time ? `${label} ${formatClock(time, token.format)}` : `${label} ${token.format}`;
		}
		case 'name':
			return 'Old name';
		case 'extension':
			return '.ext';
		case 'replace':
			if (!token.find) return 'Find and replace';
			return token.replace
				? `Replace “${token.find}” with “${token.replace}”`
				: `Remove “${token.find}”`;
		case 'case':
			return CASE_MODES.find((mode) => mode.value === token.mode)?.label ?? 'Case';
	}
}

/** Where the caret sits in the field: inside text part `part`, before character `offset`. */
export interface Caret {
	part: number;
	offset: number;
}

/**
 * The pattern with text between every two tokens and at both ends, so the caret has a place
 * on each side of a token.
 */
export function normalize(pattern: Pattern): Part[] {
	const out: Part[] = [];
	for (const part of pattern) {
		const last = out.at(-1);
		if (part.kind === 'text') {
			if (last?.kind === 'text')
				out[out.length - 1] = { kind: 'text', text: last.text + part.text };
			else out.push(part);
		} else {
			if (last?.kind !== 'text') out.push({ kind: 'text', text: '' });
			out.push(part);
		}
	}
	if (out.at(-1)?.kind !== 'text') out.push({ kind: 'text', text: '' });
	return out;
}

/** The pattern with `token` at the caret, and the caret just after it. */
export function insertToken(
	pattern: Pattern,
	caret: Caret,
	token: Token
): { pattern: Part[]; caret: Caret } {
	const parts = normalize(pattern);
	const at = parts[caret.part];
	if (at?.kind !== 'text') {
		const end = normalize([...parts, token]);
		return { pattern: end, caret: { part: end.length - 1, offset: 0 } };
	}
	const offset = Math.min(Math.max(0, caret.offset), at.text.length);
	const next = normalize([
		...parts.slice(0, caret.part),
		{ kind: 'text', text: at.text.slice(0, offset) },
		token,
		{ kind: 'text', text: at.text.slice(offset) },
		...parts.slice(caret.part + 1)
	]);
	return { pattern: next, caret: { part: caret.part + 2, offset: 0 } };
}

/** The pattern without the token at `index`, and the caret where it was. */
export function removeToken(pattern: Pattern, index: number): { pattern: Part[]; caret: Caret } {
	const parts = normalize(pattern);
	if (parts[index]?.kind === 'text' || !parts[index])
		return { pattern: parts, caret: { part: 0, offset: 0 } };
	const before = parts[index - 1];
	const offset = before?.kind === 'text' ? before.text.length : 0;
	return {
		pattern: normalize([...parts.slice(0, index), ...parts.slice(index + 1)]),
		caret: { part: Math.max(0, index - 1), offset }
	};
}

/** The pattern with text part `index` set to `text`. */
export function setText(pattern: Pattern, index: number, text: string): Part[] {
	const parts = normalize(pattern);
	if (parts[index]?.kind !== 'text') return parts;
	return parts.map((part, at) => (at === index ? { kind: 'text', text } : part));
}

/** The pattern with the token at `index` replaced by `token`. */
export function setToken(pattern: Pattern, index: number, token: Token): Part[] {
	const parts = normalize(pattern);
	if (!parts[index] || parts[index].kind === 'text') return parts;
	return parts.map((part, at) => (at === index ? token : part));
}
