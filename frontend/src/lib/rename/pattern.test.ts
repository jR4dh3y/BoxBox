import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import {
	DEFAULT_PATTERN,
	insertToken,
	normalize,
	patternProblem,
	removeToken,
	renderName,
	setText,
	tokenLabel,
	type NamedItem,
	type Pattern
} from './pattern';

const photo: NamedItem = {
	name: 'IMG_2038.JPG',
	isDir: false,
	modTime: '2026-12-27T09:12:44Z',
	takenAt: '2026-12-26T14:03:11',
	date: '2026-12-26T14:03:11'
};
const note: NamedItem = {
	name: 'notes.txt',
	isDir: false,
	modTime: '2026-11-02T08:00:00Z',
	date: '2026-11-02T08:00:00'
};
const names = (pattern: Pattern, items: NamedItem[]) =>
	items.map((item, index) => renderName(pattern, item, index));

describe('renderName', () => {
	test('the default pattern keeps every name', () => {
		assert.deepEqual(names(DEFAULT_PATTERN, [photo, note]), ['IMG_2038.JPG', 'notes.txt']);
	});

	test('numbers count from start by step, padded to the digits', () => {
		const pattern: Pattern = [
			{ kind: 'text', text: 'Lisbon ' },
			{ kind: 'number', start: 1, step: 1, digits: 3 },
			{ kind: 'extension' }
		];
		assert.deepEqual(names(pattern, [photo, photo, note]), [
			'Lisbon 001.JPG',
			'Lisbon 002.JPG',
			'Lisbon 003.txt'
		]);
		const byTen: Pattern = [{ kind: 'number', start: 10, step: -10, digits: 2 }];
		assert.deepEqual(names(byTen, [note, note, note]), ['10', '00', '-10']);
	});

	test('a taken date reads the capture time as written, without moving it to another zone', () => {
		const pattern: Pattern = [
			{ kind: 'date', source: 'taken', format: 'YYYY-MM-DD HH.mm' },
			{ kind: 'extension' }
		];
		assert.equal(renderName(pattern, photo, 0), '2026-12-26 14.03.JPG');
		assert.equal(
			renderName([{ kind: 'date', source: 'taken', format: 'YYYYMMDD' }], photo, 0),
			'20261226'
		);
	});

	test('without a capture time, taken falls back to the catalog date, then the modified time', () => {
		const taken: Pattern = [{ kind: 'date', source: 'taken', format: 'YYYY-MM' }];
		assert.equal(renderName(taken, note, 0), '2026-11');
		const plain: NamedItem = { name: 'a.txt', isDir: false, modTime: '2026-03-04T12:00:00' };
		assert.equal(
			renderName([{ kind: 'date', source: 'taken', format: 'DD-MM-YYYY' }], plain, 0),
			'04-03-2026'
		);
		assert.equal(
			renderName([{ kind: 'date', source: 'modified', format: 'YYYY-MM-DD' }], plain, 0),
			'2026-03-04'
		);
	});

	test('find and replace and case change the name before its extension, wherever they sit', () => {
		const pattern: Pattern = [
			{ kind: 'case', mode: 'lower' },
			{ kind: 'name' },
			{ kind: 'extension' },
			{ kind: 'replace', find: 'IMG_', replace: 'Trip ', regex: false }
		];
		// Replace runs after lower case, so it no longer finds the upper-case prefix.
		assert.equal(renderName(pattern, photo, 0), 'img_2038.JPG');
		const ordered: Pattern = [
			{ kind: 'replace', find: 'IMG_', replace: 'Trip ', regex: false },
			{ kind: 'case', mode: 'upper' },
			{ kind: 'name' },
			{ kind: 'extension' }
		];
		assert.equal(renderName(ordered, photo, 0), 'TRIP 2038.JPG');
	});

	test('a regular expression replaces every match and can use groups', () => {
		const pattern: Pattern = [
			{ kind: 'name' },
			{ kind: 'replace', find: '^IMG_(\\d+)$', replace: 'Photo $1', regex: true },
			{ kind: 'extension' }
		];
		assert.equal(renderName(pattern, photo, 0), 'Photo 2038.JPG');
		const literal: Pattern = [
			{ kind: 'name' },
			{ kind: 'replace', find: '.', replace: '$&', regex: false }
		];
		assert.equal(renderName(literal, { ...note, name: 'a.b.c.txt' }, 0), 'a$&b$&c');
	});

	test('title and sentence case', () => {
		const item: NamedItem = { ...note, name: 'MY summer trip.txt' };
		assert.equal(
			renderName(
				[{ kind: 'name' }, { kind: 'case', mode: 'title' }, { kind: 'extension' }],
				item,
				0
			),
			'My Summer Trip.txt'
		);
		assert.equal(
			renderName(
				[{ kind: 'name' }, { kind: 'case', mode: 'sentence' }, { kind: 'extension' }],
				item,
				0
			),
			'My summer trip.txt'
		);
	});

	test('folders and dotfiles have no extension to keep', () => {
		const folder: NamedItem = { name: 'v1.2', isDir: true, modTime: photo.modTime };
		const dotfile: NamedItem = { name: '.env', isDir: false, modTime: photo.modTime };
		const pattern: Pattern = [
			{ kind: 'name' },
			{ kind: 'text', text: ' old' },
			{ kind: 'extension' }
		];
		assert.deepEqual(names(pattern, [folder, dotfile]), ['v1.2 old', '.env old']);
	});
});

describe('patternProblem', () => {
	test('names a regular expression that does not compile', () => {
		assert.match(
			patternProblem([{ kind: 'replace', find: '(', replace: '', regex: true }]) ?? '',
			/not a valid regular expression/
		);
		assert.equal(patternProblem([{ kind: 'replace', find: '(', replace: '', regex: false }]), null);
		assert.equal(patternProblem(DEFAULT_PATTERN), null);
	});
});

describe('editing the pattern', () => {
	test('normalize keeps text around every token and merges neighbouring text', () => {
		assert.deepEqual(
			normalize([
				{ kind: 'text', text: 'a' },
				{ kind: 'text', text: 'b' },
				{ kind: 'name' },
				{ kind: 'name' }
			]),
			[
				{ kind: 'text', text: 'ab' },
				{ kind: 'name' },
				{ kind: 'text', text: '' },
				{ kind: 'name' },
				{ kind: 'text', text: '' }
			]
		);
	});

	test('a token goes in at the caret, splitting the text, and the caret moves past it', () => {
		const start = normalize([{ kind: 'text', text: 'Lisbon ' }, { kind: 'extension' }]);
		const { pattern, caret } = insertToken(
			start,
			{ part: 0, offset: 7 },
			{
				kind: 'number',
				start: 1,
				step: 1,
				digits: 3
			}
		);
		assert.deepEqual(caret, { part: 2, offset: 0 });
		assert.equal(renderName(pattern, photo, 1), 'Lisbon 002.JPG');
		const typed = setText(pattern, 2, ' ');
		assert.equal(renderName(typed, photo, 0), 'Lisbon 001 .JPG');
	});

	test('removing a token joins the text on both sides and leaves the caret between them', () => {
		const pattern = normalize([
			{ kind: 'text', text: 'a' },
			{ kind: 'name' },
			{ kind: 'text', text: 'b' }
		]);
		const removed = removeToken(pattern, 1);
		assert.deepEqual(removed.pattern, [{ kind: 'text', text: 'ab' }]);
		assert.deepEqual(removed.caret, { part: 0, offset: 1 });
	});

	test('chips show the first item’s value', () => {
		assert.equal(tokenLabel({ kind: 'number', start: 1, step: 1, digits: 3 }, photo), 'Number 001');
		assert.equal(
			tokenLabel({ kind: 'date', source: 'taken', format: 'YYYY-MM-DD' }, photo),
			'Taken 2026-12-26'
		);
		assert.equal(tokenLabel({ kind: 'extension' }, photo), '.ext');
	});
});
