/**
 * Questions an asking copy or move job waits on, parsed from the job's `question` field
 */

import { boolean, nonEmptyString, optionalByteCount, record, string } from './parse';

export type JobAnswer = 'skip' | 'rename' | 'replace' | 'merge' | 'retry' | 'continue';

/** One side of a name conflict. */
export interface EntrySide {
	isDir: boolean;
	size: number;
	modified: string;
}

export type JobQuestion =
	| {
			kind: 'conflict';
			id: string;
			/** The taken name, in the folder at virtual path `parent`. */
			name: string;
			parent: string;
			existing: EntrySide;
			incoming: EntrySide;
			/** The free name Rename uses. */
			renameTo: string;
			canMerge: boolean;
			canReplace: boolean;
	  }
	| { kind: 'failed'; id: string; path: string; error: string }
	| { kind: 'noSpace'; id: string; needed: number; free: number };

// Every field reports the same label: a bad question is one failure, whichever field broke it.
const LABEL = 'job question';

function bytes(value: unknown): number {
	const count = optionalByteCount(value, LABEL);
	if (count === undefined) throw new Error(`Invalid ${LABEL}`);
	return count;
}

function side(value: unknown): EntrySide {
	const entry = record(value, LABEL);
	return {
		isDir: boolean(entry.isDir, LABEL),
		size: bytes(entry.size),
		modified: string(entry.modified, LABEL)
	};
}

export function parseJobQuestion(value: unknown): JobQuestion {
	const question = record(value, LABEL);
	const id = nonEmptyString(question.id, LABEL);
	const text = (field: unknown) => string(field, LABEL);
	switch (question.kind) {
		case 'conflict':
			return {
				kind: 'conflict',
				id,
				name: text(question.name),
				parent: text(question.parent),
				existing: side(question.existing),
				incoming: side(question.incoming),
				renameTo: text(question.renameTo),
				canMerge: boolean(question.canMerge, LABEL),
				canReplace: boolean(question.canReplace, LABEL)
			};
		case 'failed':
			return { kind: 'failed', id, path: text(question.path), error: text(question.error) };
		case 'noSpace':
			return { kind: 'noSpace', id, needed: bytes(question.needed), free: bytes(question.free) };
	}
	throw new Error(`Invalid ${LABEL}`);
}
