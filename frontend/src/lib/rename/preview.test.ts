import assert from 'node:assert/strict';
import { describe, test } from 'node:test';
import type { ContentType, RenameResult } from '#lib/api/rename.js';
import { previewRows, problemWord, renameRequest, summary, type PreviewContext } from './preview';

const items = [
	{ path: 'home/Pictures/IMG_2038.jpg', name: 'IMG_2038.jpg', isDir: false },
	{ path: 'home/Pictures/IMG_2044.png', name: 'IMG_2044.png', isDir: false },
	{ path: 'home/Pictures/notes.txt', name: 'notes.txt', isDir: false }
];
const none: PreviewContext = { siblings: () => null, server: new Map(), contents: new Map() };

describe('previewRows', () => {
	test('unchanged names are not renamed and have no problem', () => {
		const rows = previewRows(
			items,
			items.map((item) => item.name),
			none
		);
		assert.deepEqual(
			rows.map((row) => [row.changed, row.problem]),
			[
				[false, null],
				[false, null],
				[false, null]
			]
		);
		assert.deepEqual(renameRequest(rows), []);
		assert.deepEqual(summary(rows), []);
	});

	test('two items given one name in the same folder are both the same as another', () => {
		const rows = previewRows(items, ['a.jpg', 'a.jpg', 'b.txt'], none);
		assert.deepEqual(
			rows.map((row) => row.problem?.kind ?? null),
			['duplicate', 'duplicate', null]
		);
		assert.deepEqual(renameRequest(rows), []);
		assert.deepEqual(summary(rows), [{ text: '2 items block the rename', tone: 'danger' }]);
	});

	test('a name another file has is taken, unless an item of this rename gives it up', () => {
		const context: PreviewContext = {
			...none,
			siblings: () => ['IMG_2038.jpg', 'IMG_2044.png', 'notes.txt', 'cover.jpg']
		};
		// Swapping two names is allowed; taking an untouched file's name is not.
		const rows = previewRows(items, ['IMG_2044.png', 'IMG_2038.jpg', 'cover.jpg'], context);
		assert.deepEqual(
			rows.map((row) => row.problem?.kind ?? null),
			[null, null, 'taken']
		);
		assert.equal(problemWord({ kind: 'taken' }).text, 'Name taken');
	});

	test('names the server cannot use, written as its own check says', () => {
		const rows = previewRows(items, ['a/b.jpg', 'ok.png ', '.'], none);
		assert.deepEqual(
			rows.map((row) => (row.problem?.kind === 'invalid' ? row.problem.message : null)),
			[
				'A name cannot contain / or NUL.',
				'A name cannot end with a space.',
				'This name is reserved.'
			]
		);
		assert.equal(problemWord(rows[0].problem ?? { kind: 'missing' }).text, 'Invalid');
	});

	test('the server’s answer applies only while the name it checked is still the one shown', () => {
		const answer: RenameResult = {
			path: items[0].path,
			name: 'Lisbon 1.jpg',
			newPath: 'home/Pictures/Lisbon 1.jpg',
			status: 'denied'
		};
		const context: PreviewContext = { ...none, server: new Map([[answer.path, answer]]) };
		const denied = previewRows(items, ['Lisbon 1.jpg', 'x.png', 'y.txt'], context);
		assert.equal(denied[0].problem?.kind, 'denied');
		assert.deepEqual(renameRequest(denied), []);
		assert.equal(previewRows(items, ['Lisbon 2.jpg', 'x.png', 'y.txt'], context)[0].problem, null);
	});

	test('contents that are another type warn but still rename', () => {
		const jpeg: ContentType = {
			path: items[1].path,
			type: 'a JPEG image',
			extensions: ['jpg', 'jpeg'],
			mismatch: true
		};
		const photo: ContentType = {
			path: items[0].path,
			type: 'a JPEG image',
			extensions: ['jpg', 'jpeg'],
			mismatch: false
		};
		const context: PreviewContext = {
			...none,
			contents: new Map([
				[jpeg.path, jpeg],
				[photo.path, photo]
			])
		};
		// Keeping .png keeps the server’s verdict; a new .JPEG matches; a new .txt does not.
		const rows = previewRows(items, ['Lisbon.jpg', 'Lisbon 2.png', 'notes 2.txt'], context);
		assert.deepEqual(problemWord(rows[1].problem ?? { kind: 'missing' }), {
			text: 'Is a JPEG image',
			tone: 'warning'
		});
		assert.equal(rows[0].problem, null);
		assert.equal(previewRows(items, ['IMG.JPEG', 'x.jpg', 'n.txt'], context)[0].problem, null);
		assert.equal(
			previewRows(items, ['IMG.txt', 'x.jpg', 'n.txt'], context)[0].problem?.kind,
			'contents'
		);
		assert.equal(renameRequest(rows).length, 3);
		assert.deepEqual(summary(rows), [
			{ text: '1 extension does not match its contents', tone: 'warning' }
		]);
	});
});
