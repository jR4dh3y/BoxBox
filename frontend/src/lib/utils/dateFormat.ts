/**
 * Every date the app shows, in the one format the user picked. `default` is the month-name
 * style BoxBox always had; `iso` is `2026-12-14 14:59`, in local time.
 */

export type DateFormat = 'default' | 'iso';

export const DATE_FORMAT_OPTIONS: { value: DateFormat; label: string }[] = [
	{ value: 'default', label: 'Dec 14, 2026' },
	{ value: 'iso', label: '2026-12-14 (ISO)' }
];

/** Saved settings are external data; anything unknown reads as the default. */
export function parseDateFormat(value: unknown): DateFormat {
	return value === 'iso' ? 'iso' : 'default';
}

type DateInput = Date | string | number;

function toDate(value: DateInput): Date | null {
	const date = value instanceof Date ? value : new Date(value);
	return Number.isNaN(date.getTime()) ? null : date;
}

function pad(value: number): string {
	return String(value).padStart(2, '0');
}

function isoDay(date: Date): string {
	return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())}`;
}

function isoTime(date: Date): string {
	return `${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

// The full and calendar forms follow the browser's locale; the compact listing form has always been en-US.
const FULL = new Intl.DateTimeFormat(undefined, { dateStyle: 'medium', timeStyle: 'short' });
const CALENDAR = new Intl.DateTimeFormat(undefined, {
	day: 'numeric',
	month: 'short',
	year: 'numeric'
});
const TIME = new Intl.DateTimeFormat('en-US', { hour: 'numeric', minute: '2-digit' });
const MONTH_DAY = new Intl.DateTimeFormat('en-US', { month: 'short', day: 'numeric' });
const MONTH_DAY_TIME = new Intl.DateTimeFormat('en-US', {
	month: 'short',
	day: 'numeric',
	hour: 'numeric',
	minute: '2-digit'
});
const YEAR_DAY = new Intl.DateTimeFormat('en-US', {
	year: 'numeric',
	month: 'short',
	day: 'numeric'
});
const YEAR_DAY_TIME = new Intl.DateTimeFormat('en-US', {
	year: 'numeric',
	month: 'short',
	day: 'numeric',
	hour: 'numeric',
	minute: '2-digit'
});

/** A date and time in full, for Details, Properties, hover cards and Trash. */
export function fullDate(value: DateInput, format: DateFormat): string {
	const date = toDate(value);
	if (!date) return 'Unknown';
	return format === 'iso' ? `${isoDay(date)} ${isoTime(date)}` : FULL.format(date);
}

/** A day without a time, such as when a pairing expires. */
export function calendarDate(value: DateInput, format: DateFormat): string {
	const date = toDate(value);
	if (!date) return 'Unknown';
	return format === 'iso' ? isoDay(date) : CALENDAR.format(date);
}

/**
 * The compact date of List cells and Grid tiles. The default drops what the reader can infer:
 * today shows only its time, this year drops the year. ISO always shows the whole day, so a
 * column of them lines up.
 */
export function fileDate(
	value: DateInput,
	format: DateFormat,
	withTime: boolean,
	now: Date = new Date()
): string {
	const date = toDate(value);
	if (!date) return '-';
	if (format === 'iso') return withTime ? `${isoDay(date)} ${isoTime(date)}` : isoDay(date);
	if (date.toDateString() === now.toDateString()) return `Today ${TIME.format(date)}`;
	if (date.getFullYear() === now.getFullYear())
		return (withTime ? MONTH_DAY_TIME : MONTH_DAY).format(date);
	return (withTime ? YEAR_DAY_TIME : YEAR_DAY).format(date);
}
