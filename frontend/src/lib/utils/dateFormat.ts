/**
 * Every date the app shows, in the one format the user picked. `default` is the month-name
 * style BoxBox always had; `iso` is `2026-12-14 14:59`, in local time.
 */

export type DateFormat = 'default' | 'iso';

/** Saved settings are external data; anything unknown reads as the default. */
export function parseDateFormat(value: unknown): DateFormat {
	return value === 'iso' ? 'iso' : 'default';
}

type DateInput = Date | string | number;

function toDate(value: DateInput): Date | null {
	const date = value instanceof Date ? value : new Date(value);
	return Number.isNaN(date.getTime()) ? null : date;
}

const pad = (value: number) => String(value).padStart(2, '0');
const isoDay = (date: Date) =>
	`${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
const isoTime = (date: Date) => `${pad(date.getHours())}:${pad(date.getMinutes())}`;

const DAY = { month: 'short', day: 'numeric' } as const;
const YEAR_DAY = { ...DAY, year: 'numeric' } as const;
const TIME = { hour: 'numeric', minute: '2-digit' } as const;

// A formatter keeps the time zone it was made in, so they are made again when the zone moves.
const formatters = new Map<string, Intl.DateTimeFormat>();
let zone: number | null = null;

/** `locale` undefined follows the browser; the compact listing form has always been en-US. */
function format(date: Date, options: Intl.DateTimeFormatOptions, locale?: string): string {
	const offset = new Date().getTimezoneOffset();
	if (offset !== zone) {
		formatters.clear();
		zone = offset;
	}
	const key = `${locale}${JSON.stringify(options)}`;
	let formatter = formatters.get(key);
	if (!formatter) formatters.set(key, (formatter = new Intl.DateTimeFormat(locale, options)));
	return formatter.format(date);
}

/** A date and time in full, for Details, Properties, hover cards and Trash. */
export function fullDate(value: DateInput, dateFormat: DateFormat): string {
	const date = toDate(value);
	if (!date) return 'Unknown';
	return dateFormat === 'iso'
		? `${isoDay(date)} ${isoTime(date)}`
		: format(date, { dateStyle: 'medium', timeStyle: 'short' });
}

/** A day without a time, such as when a pairing expires. */
export function calendarDate(value: DateInput, dateFormat: DateFormat): string {
	const date = toDate(value);
	if (!date) return 'Unknown';
	return dateFormat === 'iso' ? isoDay(date) : format(date, YEAR_DAY);
}

/**
 * The compact date of List cells and Grid tiles. The default drops what the reader can infer:
 * today shows only its time, this year drops the year. ISO always shows the whole day, so a
 * column of them lines up.
 */
export function fileDate(
	value: DateInput,
	dateFormat: DateFormat,
	withTime: boolean,
	now: Date = new Date()
): string {
	const date = toDate(value);
	if (!date) return '-';
	if (dateFormat === 'iso') return withTime ? `${isoDay(date)} ${isoTime(date)}` : isoDay(date);
	if (date.toDateString() === now.toDateString()) return `Today ${format(date, TIME, 'en-US')}`;
	const day = date.getFullYear() === now.getFullYear() ? DAY : YEAR_DAY;
	return format(date, withTime ? { ...day, ...TIME } : day, 'en-US');
}
