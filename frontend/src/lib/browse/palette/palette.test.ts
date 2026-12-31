import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { FileInfo } from '#lib/api/files.js';
import { getFileShortcut } from '../fileShortcuts.js';
import { allowed, searchRoots, type Grant } from './access.js';
import {
	blocked,
	needsPreview,
	previewFor,
	sameItems,
	targets,
	type CommandContext
} from './commands.js';
import { commandRows, labelParts, matchingRows, placeRows, rowId } from './rows.js';

const drive: Grant = {
	path: 'Team',
	name: 'Team',
	available: true,
	isDir: true,
	capabilities: { view: true, edit: true, delete: true, download: true, upload: true, manage: true }
};
const guest: Grant = {
	...drive,
	path: 'Team/Photos',
	name: 'Photos',
	capabilities: { ...drive.capabilities, edit: false, upload: false, delete: false, manage: false }
};
const photo: FileInfo = {
	path: 'Team/Photos/album.jpg',
	name: 'album.jpg',
	isDir: false,
	size: 15,
	modTime: '2026-01-01',
	permissions: ''
};
const note = { ...photo, path: 'Team/note.txt', name: 'note.txt' };
const here: CommandContext = {
	access: [drive],
	roots: [],
	readOnly: false,
	selected: [photo],
	favorites: new Set(),
	path: 'Team',
	clipboard: { items: [], operation: null }
};

test('Batch reviews only name a destination when it differs from the listed folders', () => {
	const other = { ...note, path: 'Team/other.txt', name: 'other.txt' };
	for (const id of ['compress', 'create-link'] as const) {
		assert.equal(previewFor(id, { ...here, selected: [note, other] }), null);
		assert.equal(previewFor(id, { ...here, selected: [note, photo] }), 'In Team');
	}
});

test('Ctrl and Cmd open the palette without taking folder search or Alt shortcuts', () => {
	const ctrl = { key: 'k', ctrlKey: true, metaKey: false, altKey: false, shiftKey: false };
	assert.equal(getFileShortcut(ctrl), 'palette');
	assert.equal(getFileShortcut({ ...ctrl, ctrlKey: false, metaKey: true, key: 'K' }), 'palette');
	assert.equal(getFileShortcut({ ...ctrl, key: 'f' }), 'search');
	assert.equal(getFileShortcut({ ...ctrl, altKey: true }), null);
	assert.equal(getFileShortcut({ ...ctrl, shiftKey: true }), null);
});

test('Only accessible roots are searched once, including direct files without their siblings', () => {
	const direct = { ...guest, isDir: false, path: note.path };
	const removed = { ...drive, path: 'Old', available: false };
	const access = [guest, direct, removed];
	assert.equal(allowed(access, note.path), true);
	for (const path of ['Team', 'Team/private', 'Team/Photos-2', 'Team/note.txt/sub', 'Old/secret'])
		assert.equal(allowed(access, path), false);
	assert.deepEqual(searchRoots(access), [guest, direct]);
	assert.deepEqual(searchRoots([...access, drive, guest]), [drive]);
	assert.match(
		blocked('open-location', { ...here, selected: [note], access }) ?? '',
		/containing folder/
	);
});

test('File commands give a reason for missing, multiple, read-only and restricted targets', () => {
	const batch = { ...here, selected: [photo, note] };
	assert.match(blocked('copy', { ...here, selected: [] }) ?? '', /Select/);
	assert.match(blocked('share', batch) ?? '', /just one/);
	// Several items open bulk rename.
	assert.equal(blocked('rename', batch), null);
	assert.match(blocked('rename', { ...batch, readOnly: true }) ?? '', /read-only/);
	assert.match(blocked('delete', { ...batch, readOnly: true }) ?? '', /read-only/);
	assert.match(blocked('share', { ...here, access: [guest] }) ?? '', /permission/);
	assert.match(blocked('delete', { ...batch, access: [guest] }) ?? '', /permission/);
	assert.equal(blocked('copy', { ...here, access: [guest], readOnly: true }), null);
	assert.equal(blocked('delete', batch), null);
	assert.ok(needsPreview('delete', here));
	assert.ok(needsPreview('compress', batch));
	assert.ok(needsPreview('copy', batch));
	assert.equal(needsPreview('properties', batch), false);
	assert.equal(sameItems([photo, note], [note, photo]), true);
	assert.equal(sameItems([photo], [{ ...photo, size: 1 }]), false);
	assert.equal(sameItems([photo], [note]), false);
});

test('Paste reviews the clipboard and checks source rights for a move', () => {
	const context: CommandContext = {
		...here,
		path: 'Elsewhere',
		access: [guest, { ...drive, path: 'Elsewhere' }],
		selected: [note],
		clipboard: { items: [photo], operation: 'cut' }
	};
	assert.deepEqual(targets('paste', context), [photo]);
	assert.match(blocked('paste', context) ?? '', /permission/);
	assert.equal(
		blocked('paste', { ...context, clipboard: { items: [photo], operation: 'copy' } }),
		null
	);
	assert.match(blocked('paste', here) ?? '', /Copy or cut/);
});

test('Custom grants distinguish uploads, editing, copying and deleting', () => {
	const withRights = (rights: Partial<Grant['capabilities']>): CommandContext => ({
		...here,
		clipboard: { items: [photo], operation: 'copy' },
		access: [{ ...drive, capabilities: { ...drive.capabilities, ...rights } }]
	});
	const noEdit = withRights({ edit: false });
	assert.equal(blocked('new-file', noEdit), null);
	assert.equal(blocked('delete', noEdit), null);
	for (const action of ['new-folder', 'create-link', 'compress', 'paste', 'cut'] as const)
		assert.match(blocked(action, noEdit) ?? '', /edit/);
	const noUpload = withRights({ upload: false });
	assert.equal(blocked('new-folder', noUpload), null);
	assert.match(blocked('new-file', noUpload) ?? '', /add files/);
	assert.match(blocked('cut', withRights({ delete: false })) ?? '', /delete/);
	assert.match(blocked('compress', withRights({ download: false })) ?? '', /download/);
});

test('Saved views respect hidden folders and whether a folder remembers its mode', () => {
	const rows = placeRows({
		access: [drive],
		roots: [],
		overrides: {},
		web: true,
		viewPerFolder: false,
		showHidden: false,
		favorites: [{ name: 'Hidden', path: 'Team/.private/Photos' }],
		views: {
			'Team/Photos': { mode: 'grid' },
			'Team/Music': { mode: 'grid', sort: { by: 'name', dir: 'desc' } }
		}
	});
	assert.deepEqual(
		rows.filter((row) => row.group === 'Saved views').map((row) => row.detail),
		['Saved sort · Team/Music']
	);
});

test('Saved views respect the current grants, and paths never collide with action names', () => {
	const places = placeRows({
		access: [guest, { ...drive, path: 'recent' }],
		roots: [],
		overrides: {},
		web: true,
		viewPerFolder: true,
		showHidden: false,
		favorites: [{ name: 'Secret', path: 'Team/Private' }],
		views: { 'Team/Photos/Trips': { mode: 'grid' }, 'Team/Secrets': { mode: 'list' } }
	});
	assert.equal(new Set(places.map(rowId)).size, places.length);
	assert.equal(
		places.some((row) => row.label.startsWith('Secret')),
		false
	);
	assert.equal(matchingRows(places, 'trips', 'Places', false)[0]?.group, 'Saved views');
	const rows = commandRows({ ...here, web: true, search: false }, null);
	assert.equal(matchingRows(rows, 'delete', 'All', true)[0]?.key, 'delete');
	assert.equal(matchingRows(rows, 'preview', 'Actions', true)[0]?.key, 'preview');
	assert.equal(matchingRows(rows, 'copy', 'Files', true).length, 0);
});

test('palette highlights literal matches without changing the filename', () => {
	assert.deepEqual(labelParts('🗂 A.[a.].txt', ' a. '), ['🗂 ', 'A.', '[', 'a.', '].txt']);
	assert.deepEqual(labelParts('Photo.jpg', '   '), ['Photo.jpg']);
	assert.deepEqual(labelParts('İstanbul.txt', 'TXT'), ['İstanbul.', 'txt', '']);
});

test('Smart folders and collections open as saved views; the gallery and saving a search are actions', () => {
	const places = placeRows({
		access: [drive],
		roots: [],
		overrides: {},
		web: true,
		viewPerFolder: false,
		showHidden: false,
		favorites: [],
		views: {},
		smartFolders: [{ id: 's1', name: 'December photos' }],
		collections: [{ id: 'c1', name: 'Wedding picks', count: 2 }]
	});
	const saved = matchingRows(places, 'wedding', 'All', false);
	assert.equal(saved[0]?.group, 'Saved views');
	assert.deepEqual(saved[0]?.target, { kind: 'page', place: { kind: 'collection', id: 'c1' } });
	assert.deepEqual(matchingRows(places, 'december', 'Places', false)[0]?.target, {
		kind: 'page',
		place: { kind: 'smart-folder', id: 's1' }
	});
	const searching = commandRows({ ...here, web: true, search: true }, null);
	assert.equal(matchingRows(searching, 'gallery', 'Actions', false)[0]?.label, 'Open gallery');
	assert.equal(matchingRows(searching, 'save search', 'Actions', false)[0]?.label, 'Save search');
	const browsing = commandRows({ ...here, web: true, search: false }, null);
	assert.equal(
		browsing.some((row) => row.label === 'Save search'),
		false
	);
	const many = commandRows({ ...here, selected: [photo, note], web: true, search: false }, null);
	assert.equal(many.find((row) => row.key === 'rename')?.label, 'Rename…');
	assert.equal(many.find((row) => row.key === 'add-to-collection')?.reason, null);
});
