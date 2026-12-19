import assert from 'node:assert/strict';
import { test } from 'node:test';
import { PermissionWrites } from './permissionWrites.svelte';
import {
	PERMISSION_CLASSES,
	modeString,
	octalMode,
	permissionSegments,
	toggleBit
} from './permissions';

const [owner, group] = PERMISSION_CLASSES;
const session = new AbortController().signal;

test('segments name Run for files, Open for folders, and hide it where execute means nothing', () => {
	const labels = (isDir: boolean, runnable: boolean) =>
		permissionSegments(0o640, owner.bits, isDir, runnable).map(
			(segment) => `${segment.label}:${segment.on}`
		);
	assert.deepEqual(labels(false, true), ['Read:true', 'Write:true', 'Run:false']);
	assert.deepEqual(labels(true, true), ['Read:true', 'Write:true', 'Open:false']);
	assert.deepEqual(labels(false, false), ['Read:true', 'Write:true']);
	assert.deepEqual(
		permissionSegments(0o640, group.bits, false, false).map((segment) => segment.on),
		[true, false]
	);
});

test('a toggle flips one bit and never reaches the set-id or sticky bits', () => {
	assert.equal(toggleBit(0o644, 0o100), 0o744);
	assert.equal(toggleBit(0o744, 0o100), 0o644);
	assert.equal(toggleBit(0o7777, 0o002), 0o775);
	assert.equal(modeString(0o750, 'd'), 'drwxr-x---');
	assert.equal(modeString(0o604, '-'), '-rw----r--');
	assert.equal(octalMode(0o7), '007');
});

test('clicks during a write fold into one next write built on the shown mode', async () => {
	const written: number[] = [];
	const answers: (() => void)[] = [];
	const writes = PermissionWrites.open(
		'home/fold',
		0o644,
		(mode) => {
			written.push(mode);
			return new Promise((resolve) => answers.push(() => resolve(mode)));
		},
		() => assert.fail('nothing failed'),
		session
	);
	writes.toggle(0o100);
	writes.toggle(0o010);
	writes.toggle(0o001);
	assert.equal(writes.shown, 0o755);
	assert.deepEqual(written, [0o744], 'only the first click is written while it runs');
	answers.shift()?.();
	await new Promise((resolve) => setTimeout(resolve, 0));
	assert.deepEqual(written, [0o744, 0o755]);
	assert.equal(writes.writing, true);
	answers.shift()?.();
	await new Promise((resolve) => setTimeout(resolve, 0));
	assert.equal(writes.writing, false);
	assert.equal(writes.shown, 0o755);
});

test('a refused write shows why and falls back to the last mode the server confirmed', async () => {
	const writes = PermissionWrites.open(
		'home/refused',
		0o644,
		async (mode) => {
			if (mode & 0o020) throw new Error('Only the owner can change these permissions');
			return mode;
		},
		() => assert.fail('the dialog is still open'),
		session
	);
	writes.toggle(0o020);
	assert.equal(writes.shown, 0o664);
	await new Promise((resolve) => setTimeout(resolve, 0));
	assert.equal(writes.shown, 0o644);
	assert.equal(writes.error, 'Only the owner can change these permissions');
	writes.toggle(0o100);
	assert.equal(writes.error, null);
	await new Promise((resolve) => setTimeout(resolve, 0));
	assert.equal(writes.shown, 0o744);
});

test('a write that fails after the dialog closed is reported, not left on the closed dialog', async () => {
	let refuse!: (error: Error) => void;
	const reported: string[] = [];
	const writes = PermissionWrites.open(
		'home/late',
		0o644,
		() => new Promise((_, reject) => (refuse = reject)),
		(message) => reported.push(message),
		session
	);
	writes.toggle(0o020);
	writes.close();
	refuse(new Error('Mount point is read-only'));
	await new Promise((resolve) => setTimeout(resolve, 0));
	assert.deepEqual(reported, ['Mount point is read-only']);
	assert.equal(writes.error, null);
});

test('a reopened dialog continues the writes still running for the path', async () => {
	const written: number[] = [];
	const answers: (() => void)[] = [];
	const write = (mode: number) => {
		written.push(mode);
		return new Promise<number>((resolve) => answers.push(() => resolve(mode)));
	};
	const fail = () => assert.fail('nothing failed');
	const first = PermissionWrites.open('home/reopened', 0o644, write, fail, session);
	first.toggle(0o100);
	first.toggle(0o010);
	first.close();
	// Properties read the mode before the queued writes landed.
	const reopened = PermissionWrites.open('home/reopened', 0o644, write, fail, session);
	assert.equal(reopened.shown, 0o754, 'the reopened controls show the pending mode');
	reopened.toggle(0o001);
	for (let answer = answers.shift(); answer; answer = answers.shift()) {
		answer();
		await new Promise((resolve) => setTimeout(resolve, 0));
	}
	assert.deepEqual(written, [0o744, 0o755], 'one queue, with the newest click written last');
	assert.equal(reopened.shown, 0o755);
	reopened.close();
	// Idle and closed: the next dialog starts from the server's mode.
	const later = PermissionWrites.open('home/reopened', 0o700, write, fail, session);
	assert.equal(later.shown, 0o700);
	later.close();
});

test('signing out drops queued clicks and aborts the running write', async () => {
	const written: number[] = [];
	const aborted: number[] = [];
	const write = (mode: number, signal: AbortSignal) => {
		written.push(mode);
		return new Promise<number>((resolve, reject) => {
			signal.addEventListener('abort', () => {
				aborted.push(mode);
				reject(new DOMException('Aborted', 'AbortError'));
			});
			if (!signal.aborted) setTimeout(() => resolve(mode), 50);
		});
	};
	const reported: string[] = [];
	const report = (message: string) => reported.push(message);
	const signedIn = new AbortController();
	const old = PermissionWrites.open('home/account', 0o644, write, report, signedIn.signal);
	old.toggle(0o100);
	old.toggle(0o010);
	old.close();
	signedIn.abort();
	await new Promise((resolve) => setTimeout(resolve, 0));
	assert.deepEqual(aborted, [0o744], 'the running write stops with the old session');
	assert.deepEqual(reported, [], 'an aborted write is not a failure to report');

	// The next account opens the path from its own server answer.
	const next = new AbortController();
	const writes = PermissionWrites.open('home/account', 0o600, write, report, next.signal);
	assert.equal(writes.shown, 0o600);
	await new Promise((resolve) => setTimeout(resolve, 80));
	assert.deepEqual(written, [0o744], 'the queued click was never sent');
	writes.close();
});
