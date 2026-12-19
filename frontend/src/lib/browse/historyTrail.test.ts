import assert from 'node:assert/strict';
import { test } from 'node:test';
import { HistoryTrail } from './historyTrail';

test('the trail keeps Recent apart from the drives across a reload, so Back can name it', () => {
	const stored = new Map<string, string>();
	const storage = {
		getItem: (key: string) => stored.get(key) ?? null,
		setItem: (key: string, value: string) => void stored.set(key, value)
	};
	const trail = new HistoryTrail(storage);
	trail.arrive(0, { kind: 'folder', path: '' }, false);
	trail.arrive(1, { kind: 'recent' }, true);
	trail.leave(1, ['media/a.txt']);
	trail.arrive(2, { kind: 'folder', path: 'media' }, true);

	const reloaded = new HistoryTrail(storage);
	assert.deepEqual(
		reloaded.around(2, true, 2).map(({ entry }) => entry.place),
		[{ kind: 'recent' }, { kind: 'folder', path: '' }]
	);
	reloaded.arrive(1, { kind: 'recent' }, false);
	assert.deepEqual(reloaded.at(1)?.selected, ['media/a.txt']);
	reloaded.arrive(1, { kind: 'folder', path: '' }, false);
	assert.deepEqual(reloaded.at(1)?.selected, []);
});

test('a tab opened before Recent keeps its folder and selection', () => {
	const trail = new HistoryTrail({
		getItem: () => JSON.stringify([{ path: 'home', selected: ['home/file'] }]),
		setItem: () => {}
	});
	assert.deepEqual(trail.at(0), {
		place: { kind: 'folder', path: 'home' },
		selected: ['home/file']
	});
});
