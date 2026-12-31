/**
 * What bulk rename's preview says about each new name: problems the browser can see, the
 * server's answer to a dry run, and extensions that do not match the contents.
 */
import type { ContentType, RenameResult } from '#lib/api/rename.js';
import { parentFolder } from '#lib/browse/details.js';
import { splitName } from './pattern.js';

/** Every problem except a content warning blocks the batch. */
export type Problem =
	| { kind: 'taken' }
	| { kind: 'duplicate' }
	| { kind: 'invalid'; message: string }
	| { kind: 'denied' }
	| { kind: 'missing' }
	| { kind: 'failed' }
	| { kind: 'contents'; type: string };

export interface PreviewItem {
	path: string;
	name: string;
	isDir: boolean;
}

export interface PreviewRow {
	path: string;
	name: string;
	newName: string;
	changed: boolean;
	problem: Problem | null;
}

export interface PreviewContext {
	/** Every name in `folder`, when its listing is held. */
	siblings: (folder: string) => readonly string[] | null;
	/** The server's dry run or rename, by path; used while the name it checked is still the one shown. */
	server: ReadonlyMap<string, RenameResult>;
	contents: ReadonlyMap<string, ContentType>;
}

const encoder = new TextEncoder();

/** Why a name cannot be used, as the server's own check says it. */
export function invalidName(name: string): string | null {
	if (name === '') return 'A name is required.';
	if (name === '.' || name === '..') return 'This name is reserved.';
	if (name.includes('/') || name.includes('\0')) return 'A name cannot contain / or NUL.';
	if (encoder.encode(name).length > 255) return 'This name is longer than 255 bytes.';
	if (name !== name.trimEnd()) return 'A name cannot end with a space.';
	return null;
}

export function blocks(problem: Problem | null): boolean {
	return problem !== null && problem.kind !== 'contents';
}

function serverProblem(result: RenameResult): Problem | null {
	switch (result.status) {
		case 'taken':
		case 'duplicate':
		case 'denied':
		case 'missing':
		case 'failed':
			return { kind: result.status };
		case 'invalid':
			return { kind: 'invalid', message: result.message ?? 'This name cannot be used.' };
		default:
			return null;
	}
}

/** The contents' type when the new extension names something else. */
function contentsProblem(
	item: PreviewItem,
	newName: string,
	check: ContentType | undefined
): Problem | null {
	if (item.isDir || !check?.type || check.extensions.length === 0) return null;
	const before = splitName(item.name, false).extension.slice(1).toLowerCase();
	const after = splitName(newName, false).extension.slice(1).toLowerCase();
	const mismatch =
		after === before ? check.mismatch : after !== '' && !check.extensions.includes(after);
	return mismatch ? { kind: 'contents', type: check.type } : null;
}

export function previewRows(
	items: readonly PreviewItem[],
	newNames: readonly string[],
	context: PreviewContext
): PreviewRow[] {
	// Names given up by items that change are free for the others, as the server allows.
	const leaving = new Map<string, Set<string>>();
	const arriving = new Map<string, Map<string, number>>();
	items.forEach((item, index) => {
		const newName = newNames[index] ?? item.name;
		if (newName === item.name) return;
		const folder = parentFolder(item.path);
		if (!leaving.has(folder)) leaving.set(folder, new Set());
		leaving.get(folder)?.add(item.name);
		const counts = arriving.get(folder) ?? new Map<string, number>();
		counts.set(newName, (counts.get(newName) ?? 0) + 1);
		arriving.set(folder, counts);
	});
	return items.map((item, index) => {
		const newName = newNames[index] ?? item.name;
		const changed = newName !== item.name;
		const row: PreviewRow = { path: item.path, name: item.name, newName, changed, problem: null };
		if (!changed) return row;
		const folder = parentFolder(item.path);
		const invalid = invalidName(newName);
		const answer = context.server.get(item.path);
		if (invalid) row.problem = { kind: 'invalid', message: invalid };
		else if ((arriving.get(folder)?.get(newName) ?? 0) > 1) row.problem = { kind: 'duplicate' };
		else if (context.siblings(folder)?.includes(newName) && !leaving.get(folder)?.has(newName))
			row.problem = { kind: 'taken' };
		else if (answer && answer.name === newName) row.problem = serverProblem(answer);
		row.problem ??= contentsProblem(item, newName, context.contents.get(item.path));
		return row;
	});
}

export type Tone = 'danger' | 'warning';

/** The word a problem is written as, in its colour. */
export function problemWord(problem: Problem): { text: string; tone: Tone } {
	switch (problem.kind) {
		case 'taken':
			return { text: 'Name taken', tone: 'danger' };
		case 'duplicate':
			return { text: 'Same as another', tone: 'danger' };
		case 'invalid':
			return { text: 'Invalid', tone: 'danger' };
		case 'denied':
			return { text: 'Not allowed', tone: 'danger' };
		case 'missing':
			return { text: 'Gone', tone: 'danger' };
		case 'failed':
			return { text: 'Not renamed', tone: 'danger' };
		case 'contents':
			return { text: `Is ${problem.type}`, tone: 'warning' };
	}
}

const plural = (count: number, one: string, many: string) => `${count} ${count === 1 ? one : many}`;

/** The footer's account of the problems, worst first; empty when there are none. */
export function summary(rows: readonly PreviewRow[]): { text: string; tone: Tone }[] {
	const blocked = rows.filter((row) => blocks(row.problem)).length;
	const warned = rows.filter((row) => row.problem?.kind === 'contents').length;
	const lines: { text: string; tone: Tone }[] = [];
	if (blocked > 0)
		lines.push({
			text: plural(blocked, 'item blocks the rename', 'items block the rename'),
			tone: 'danger'
		});
	if (warned > 0)
		lines.push({
			text:
				warned === 1
					? '1 extension does not match its contents'
					: `${warned} extensions do not match their contents`,
			tone: 'warning'
		});
	return lines;
}

/** What to send: all changed items together once every conflict is resolved. */
export function renameRequest(rows: readonly PreviewRow[]): { path: string; name: string }[] {
	if (rows.some((row) => blocks(row.problem))) return [];
	return rows.filter((row) => row.changed).map((row) => ({ path: row.path, name: row.newName }));
}
