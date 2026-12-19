import assert from 'node:assert/strict';
import { test } from 'node:test';
import { basenameEnd, unusedName } from './names';

test('a copy takes the first free name before the extension, as the desktop app names it', () => {
	const taken = (name: string) => ['untitled.txt', 'untitled 2.txt', 'New folder'].includes(name);
	assert.equal(unusedName('untitled.txt', false, taken), 'untitled 3.txt');
	assert.equal(unusedName('New folder', true, taken), 'New folder 2');
	assert.equal(unusedName('notes', false, taken), 'notes');
	assert.equal(basenameEnd('.bashrc', false), 7);
	assert.equal(basenameEnd('my.folder', true), 9);
});
