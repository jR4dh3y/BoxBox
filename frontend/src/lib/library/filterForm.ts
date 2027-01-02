/**
 * A smart folder's filter as its dialog edits it: words, a kind, a folder and a date. Parts the
 * dialog does not show, such as a size or a camera, stay as they were saved.
 */
import type { ItemKind } from '#lib/api/catalogItem.js';
import type { DayRange, LibraryQuery } from '#lib/api/library.js';

export const KIND_CHOICES = [
	{ value: 'any', label: 'Any kind', kinds: [] },
	{ value: 'media', label: 'Photos and videos', kinds: ['image', 'video'] },
	{ value: 'photos', label: 'Photos', kinds: ['image'] },
	{ value: 'videos', label: 'Videos', kinds: ['video'] },
	{ value: 'audio', label: 'Audio', kinds: ['audio'] },
	{ value: 'documents', label: 'Documents', kinds: ['pdf', 'document', 'text'] }
] as const satisfies readonly { value: string; label: string; kinds: readonly ItemKind[] }[];
export type KindChoice = (typeof KIND_CHOICES)[number]['value'] | 'saved';

export const DATE_CHOICES = [
	{ value: 'any', label: 'Any time', days: 0 },
	{ value: '7', label: 'Last 7 days', days: 7 },
	{ value: '30', label: 'Last 30 days', days: 30 },
	{ value: '365', label: 'Last 12 months', days: 365 }
] as const;
export type DateChoice = (typeof DATE_CHOICES)[number]['value'] | 'saved';

export interface FilterForm {
	text: string;
	/** `saved` keeps kinds the choices do not name. */
	kind: KindChoice;
	/** A virtual folder, or '' for every indexed folder. */
	scope: string;
	/** `saved` keeps a range of days the choices do not name. */
	date: DateChoice;
	includeHidden: boolean;
}

const sameKinds = (a: readonly string[], b: readonly string[]) =>
	a.length === b.length && a.every((kind) => b.includes(kind));

export function formOf(query: LibraryQuery): FilterForm {
	const kinds = query.kinds ?? [];
	const kind = KIND_CHOICES.find((choice) => sameKinds(choice.kinds, kinds))?.value ?? 'saved';
	const range = query.date;
	const date =
		range === undefined
			? 'any'
			: 'lastDays' in range
				? (DATE_CHOICES.find((choice) => choice.days === range.lastDays)?.value ?? 'saved')
				: 'saved';
	return {
		text: query.text ?? '',
		kind,
		// A filter of several folders keeps them; the dialog shows the first.
		scope: query.scope?.[0] ?? '',
		date,
		includeHidden: query.includeHidden ?? false
	};
}

export function queryOf(form: FilterForm, saved: LibraryQuery): LibraryQuery {
	// What the dialog does not show stays as saved.
	const { modified, size, camera, extensions, sort, order } = saved;
	const kinds =
		form.kind === 'saved'
			? saved.kinds
			: [...(KIND_CHOICES.find((choice) => choice.value === form.kind)?.kinds ?? [])];
	const days = DATE_CHOICES.find((choice) => choice.value === form.date)?.days ?? 0;
	const date: DayRange | undefined =
		form.date === 'saved' ? saved.date : days > 0 ? { lastDays: days } : undefined;
	const scope =
		form.scope === '' ? undefined : saved.scope?.[0] === form.scope ? saved.scope : [form.scope];
	const text = form.text.trim();
	return {
		...(text ? { text } : {}),
		...(kinds?.length ? { kinds } : {}),
		...(scope ? { scope } : {}),
		...(date ? { date } : {}),
		...(modified ? { modified } : {}),
		...(size ? { size } : {}),
		...(camera ? { camera } : {}),
		...(extensions ? { extensions } : {}),
		...(form.includeHidden ? { includeHidden: true } : {}),
		...(sort ? { sort } : {}),
		...(order ? { order } : {})
	};
}
