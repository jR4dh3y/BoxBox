import assert from 'node:assert/strict';
import {
	existsSync,
	mkdirSync,
	mkdtempSync,
	readFileSync,
	rmSync,
	utimesSync,
	writeFileSync
} from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Browser, Page } from 'playwright';
import { nonEmptyString, record } from '../../src/lib/api/parse';
import { chunkPath } from './lazy-load-errors';
import { startServer } from './server';

function palette(page: Page) {
	const dialog = page.getByRole('dialog', { name: 'Command palette' });
	const input = dialog.getByRole('combobox', { name: 'Search files, places and actions' });
	const grid = page.getByRole('grid');
	const option = (name: string) =>
		dialog.getByRole('option').filter({ has: page.getByText(name, { exact: true }) });
	const key = (key: string) => page.keyboard.press(key);
	async function find(text: string, name: string) {
		await key('Control+k');
		await input.fill(text);
		const row = option(name);
		await row.waitFor();
		return row;
	}
	async function choose(text: string, name: string) {
		const row = await find(text, name);
		await row.and(dialog.locator('[aria-disabled="false"]')).waitFor();
		assert.equal(await row.getAttribute('aria-selected'), 'true', name);
		await key('Enter');
	}
	async function cancel() {
		await key('Escape');
		await dialog.waitFor({ state: 'hidden' });
	}
	return { dialog, input, grid, key, option, find, choose, cancel };
}

async function navigation(page: Page, url: string) {
	const { dialog, input, grid, key, option, find, choose, cancel } = palette(page);
	for (const view of ['list', 'grid']) {
		await page.goto(url + '/browse?path=perf/Portfolio&view=' + view);
		await grid.getByText('Brief 000.txt', { exact: true }).waitFor();
		await grid.focus();
		await find('rename', 'Rename');
		await dialog.getByText('Select a file or folder first.', { exact: true }).waitFor();
		await key('Enter');
		assert.equal(await input.isVisible(), true);
		await input.fill('brief 499');
		const result = option('Brief 499.txt');
		await result.waitFor();
		assert.equal(await result.locator('mark').innerText(), 'Brief 499');
		assert.equal((await result.boundingBox())?.height, 32);
		const reveal = await dialog
			.getByRole('button', { name: 'Show in folder', exact: true })
			.boundingBox();
		const open = await dialog.getByRole('button', { name: 'Open', exact: true }).boundingBox();
		assert.ok(reveal && open && reveal.y === open.y && reveal.x + reveal.width < open.x);
		assert.equal(
			await dialog.getByRole('option').count(),
			1,
			'hidden files and hidden ancestors stay hidden'
		);
		await key('Alt+Enter');
		await dialog.waitFor({ state: 'hidden' });
		await grid.locator('[aria-selected=true]').filter({ hasText: 'Brief 499.txt' }).waitFor();
		assert.equal(new URL(page.url()).searchParams.get('view'), view);
	}
	await choose('vault', 'Vault');
	await grid.getByText('Vault notes.txt', { exact: true }).click();
	await find('delete', 'Move to Trash');
	await dialog.getByText('This location is read-only.').waitFor();
	await input.fill('brief 499');
	await option('Brief 499.txt').waitFor();
	await key('Alt+Enter');
	await grid.locator('[aria-selected=true]').filter({ hasText: 'Brief 499.txt' }).waitFor();
	assert.equal(new URL(page.url()).searchParams.get('path'), 'perf/Portfolio');
	await find('vault notes', 'Vault notes.txt');
	await page.context().setOffline(true);
	await dialog.getByText(/Offline/).waitFor();
	assert.equal(await option('Vault notes.txt').count(), 0);
	await page.context().setOffline(false);
	await option('Vault notes.txt').waitFor();
	await cancel();
	await choose('shortcuts', 'Keyboard shortcuts');
	await page.getByRole('dialog').filter({ hasText: 'Command palette' }).waitFor();
	await key('Escape');
}

async function checkHeader(page: Page, role: 'group' | 'combobox') {
	const { dialog, input } = palette(page);
	const search = await input.locator('..').boundingBox();
	const filters = await dialog.getByRole(role, { name: 'Search in' }).boundingBox();
	assert.ok(search && filters && search.x + search.width <= filters.x);
	assert.equal(filters.y, search.y);
	assert.equal(filters.height, search.height);
	if (role === 'group') {
		const panel = await dialog.boundingBox();
		assert.ok(panel && panel.width <= 580 && panel.height <= 422);
		assert.equal(search.height, 32);
	}
}

async function checkReview(page: Page, action: string, initial: string) {
	const { dialog } = palette(page);
	const back = dialog.getByRole('button', { name: 'Back', exact: true });
	const confirm = dialog.getByRole('button', { name: action, exact: true });
	const [left, count, right, list, panel] = await Promise.all([
		back.boundingBox(),
		dialog.getByRole('heading', { name: '2 items' }).boundingBox(),
		confirm.boundingBox(),
		dialog.getByRole('list').boundingBox(),
		dialog.boundingBox()
	]);
	assert.ok(left && count && right && list && panel);
	assert.ok(left.x + left.width <= count.x && count.x + count.width <= right.x);
	assert.equal(left.y + left.height / 2, right.y + right.height / 2);
	assert.ok(right.y + right.height <= list.y);
	assert.equal(list.y + list.height, panel.y + panel.height - 1);
	assert.equal(await confirm.innerText(), action);
	assert.ok(
		await dialog
			.getByRole('button', { name: initial, exact: true })
			.evaluate((button) => button === document.activeElement)
	);
}

async function firstOpen(page: Page, url: string) {
	const { dialog, grid, key, choose, option, find, cancel } = palette(page);
	await page.goto(url + '/browse?path=perf/Work');
	await grid.getByText('First.txt', { exact: true }).waitFor();
	await grid.focus();
	await page.context().setOffline(true);
	await key('Control+k');
	await page.getByText('Offline. Waiting to reconnect…').waitFor();
	await key('Escape');
	await page.getByText('Offline. Waiting to reconnect…').waitFor({ state: 'hidden' });
	await key('Control+k');
	await page.getByText('Offline. Waiting to reconnect…').waitFor();
	await page.context().setOffline(false);
	await dialog.waitFor();
	await checkHeader(page, 'group');
	await cancel();
	await grid.focus();
	await choose('grid view', 'Grid view');
	await page.waitForURL(/view=grid/);
	await choose('vault', 'Vault');
	await grid.getByText('Vault notes.txt', { exact: true }).waitFor();
	await find('saved views', 'Work');
	await dialog.getByText('Grid · perf/Work', { exact: true }).waitFor();
	await key('Enter');
	await grid.getByText('First.txt', { exact: true }).waitFor();
	assert.equal(new URL(page.url()).searchParams.get('path'), 'perf/Work');
	await key('Meta+k');
	const track = dialog.getByRole('group', { name: 'Search in' });
	for (const name of ['All', 'Files', 'Places', 'Actions']) {
		const segment = track.getByRole('button', { name, exact: true });
		await segment.click();
		assert.equal(await segment.getAttribute('aria-pressed'), 'true');
		await track.evaluate(async (node) => {
			await Promise.all(
				node.getAnimations({ subtree: true }).map((animation) => animation.finished)
			);
		});
		const thumb = await track.locator('[aria-hidden=true]').boundingBox();
		assert.deepEqual(thumb, await segment.boundingBox());
	}
	await option('Settings').waitFor();
	const reason = dialog.getByText('Select a file or folder first.', { exact: true });
	assert.equal(await reason.count(), 0);
	await key('ArrowUp');
	await reason.waitFor();
	assert.equal(await reason.count(), 1);
	await key('ArrowDown');
	assert.equal(await reason.count(), 0);
	await cancel();
	await choose('list view', 'List view');
	await page.waitForURL(/view=list/);
}

async function touch(browser: Browser, server: Awaited<ReturnType<typeof startServer>>) {
	const context = await browser.newContext({
		viewport: { width: 360, height: 740 },
		isMobile: true,
		hasTouch: true
	});
	try {
		const page = await context.newPage();
		const { dialog, grid, option } = palette(page);
		assert.ok(
			(
				await context.request.post(server.url + '/api/v1/auth/login', { data: server.credentials })
			).ok()
		);
		await page.goto(server.url + '/browse?path=perf/Work');
		const file = grid.getByText('First.txt', { exact: true });
		await file.waitFor();
		await page.getByRole('button', { name: 'Command palette', exact: true }).last().tap();
		await checkHeader(page, 'combobox');
		await dialog.getByRole('combobox', { name: 'Search in' }).selectOption('Places');
		await option('Vault').waitFor();
		await dialog.getByRole('button', { name: 'Close command palette' }).tap();

		// Also exercise the reduced height available over a software keyboard.
		await page.setViewportSize({ width: 360, height: 388 });
		await page.getByRole('button', { name: 'Command palette', exact: true }).last().tap();
		await dialog
			.getByRole('combobox', { name: 'Search files, places and actions' })
			.fill('first.txt');
		await option('First.txt').waitFor();
		const reveal = dialog.getByRole('button', { name: 'Show in folder', exact: true });
		assert.ok(
			await reveal.evaluate((el) => el.getBoundingClientRect().bottom <= window.innerHeight)
		);
		await reveal.tap();
		await grid.locator('[aria-selected=true]').filter({ hasText: 'First.txt' }).waitFor();
		await page.setViewportSize({ width: 360, height: 740 });
		await page.reload();
		await file.waitFor();

		const cdp = await context.newCDPSession(page);
		const bounds = await file.boundingBox();
		assert.ok(bounds);
		const point = { x: bounds.x + bounds.width / 2, y: bounds.y + bounds.height / 2 };
		await cdp.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
		await page.getByRole('button', { name: 'Cancel selection' }).waitFor();
		await cdp.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
		await grid.getByText('Second.txt', { exact: true }).tap();
		await page.getByRole('button', { name: 'Command palette', exact: true }).last().tap();
		await dialog.getByText('2 selected', { exact: true }).waitFor();
		await option('Move to Trash').tap();
		await dialog.getByText('2 items', { exact: true }).waitFor();
		await checkReview(page, 'Move to Trash', 'Back');
		await dialog.getByRole('button', { name: 'Back', exact: true }).tap();
		await option('Move to Trash').tap();
		await dialog.getByText('2 items', { exact: true }).waitFor();
		assert.equal(await dialog.locator('p').count(), 0);
		assert.ok(
			await dialog.evaluate((el) => {
				const rect = el.getBoundingClientRect();
				return (
					rect.left >= 0 &&
					rect.right <= window.innerWidth &&
					rect.bottom <= window.innerHeight &&
					el.scrollWidth <= el.clientWidth
				);
			}),
			'preview and controls fit the phone'
		);
		await dialog.getByRole('button', { name: 'Close command palette' }).tap();
		await page.getByText('2 selected', { exact: true }).waitFor();
	} finally {
		await context.close();
	}
}

async function review(page: Page, url: string, mount: string) {
	const { dialog, grid, key, choose, cancel } = palette(page);
	await page.goto(url + '/browse?path=perf/Work');
	await grid.getByText('First.txt', { exact: true }).waitFor();
	await grid.focus();
	await key('Control+a');
	await choose('compress', 'Compress to ZIP');
	await dialog.getByText('2 items', { exact: true }).waitFor();
	await checkReview(page, 'Compress to ZIP', 'Compress to ZIP');
	assert.equal(await dialog.getByText('In perf/Work', { exact: true }).count(), 0);
	for (const name of ['First.txt', 'Second.txt'])
		await dialog.getByText(name, { exact: true }).waitFor();
	await cancel();
	assert.ok(await grid.evaluate((el) => el === document.activeElement));
	assert.equal(await grid.locator('[aria-selected=true]').count(), 2);
	const archive = join(mount, 'Work', 'Archive.zip');
	assert.ok(!existsSync(archive));
	await choose('compress', 'Compress to ZIP');
	await dialog.getByRole('button', { name: 'Compress to ZIP' }).click();
	await page.waitForFunction(
		() =>
			document.querySelector('input[value*="Archive"]') ||
			document.body.innerText.includes('Archive.zip')
	);
	await key('Escape');
	assert.equal(readFileSync(archive).subarray(0, 2).toString(), 'PK');
	await grid.getByText('First.txt', { exact: true }).click();
	await choose('copy', 'Copy');
	await dialog.waitFor({ state: 'hidden' });
	await choose('delivery', 'Delivery');
	await grid.waitFor();
	await choose('paste', 'Paste');
	await dialog.getByText('First.txt', { exact: true }).waitFor();
	await dialog.getByText('Copy to perf/Delivery', { exact: true }).waitFor();
	await dialog.getByRole('button', { name: 'Paste', exact: true }).click();
	await grid.getByText('First.txt', { exact: true }).click();
	const copy = join(mount, 'Delivery', 'First.txt');
	assert.equal(readFileSync(copy, 'utf8'), 'First.txt');
	await choose('delete', 'Move to Trash');
	await dialog.getByRole('button', { name: 'Back', exact: true }).waitFor();
	assert.equal(await dialog.getByText('1 item', { exact: true }).count(), 0);
	await key('Enter');
	await dialog.getByRole('combobox', { name: 'Search files, places and actions' }).waitFor();
	assert.ok(existsSync(copy), 'Enter alone cannot approve deletion');
	await key('Enter');
	await dialog.getByRole('button', { name: 'Move to Trash', exact: true }).click();
	await grid.getByText('First.txt', { exact: true }).waitFor({ state: 'hidden' });
	assert.ok(!existsSync(copy));
	assert.ok(existsSync(join(mount, 'Work', 'First.txt')));
}

async function holdChunk(page: Page, source: string) {
	const pattern = '**/' + chunkPath(source);
	let release!: () => void;
	const held = new Promise<void>((resolve) => (release = resolve));
	await page.route(pattern, async (route) => {
		await held;
		await route.continue();
	});
	return { release, requested: page.waitForRequest(pattern) };
}

async function lazyPaletteInput(page: Page, url: string) {
	const { grid, input, cancel } = palette(page);
	await page.goto(url + '/browse?path=perf/Work');
	await grid.getByText('First.txt', { exact: true }).click();
	await grid.focus();
	const { release, requested } = await holdChunk(page, 'src/lib/components/CommandPalette.svelte');
	try {
		await page.keyboard.press('Control+k');
		await requested;
		await page.keyboard.type('discard');
		await page.keyboard.press('Escape');
		await page.keyboard.press('Control+k');
		await page.keyboard.type('zinc');
		await page.keyboard.press('Delete');
		assert.equal(
			await grid.locator('[aria-selected=true]').filter({ hasText: 'First.txt' }).count(),
			1
		);
		assert.equal(
			await page.getByRole('dialog').count(),
			0,
			'the grid must not delete while the palette loads'
		);
		release();
		await input.waitFor();
		assert.equal(await input.inputValue(), 'zinc');
		await cancel();
		assert.equal(await page.getByRole('dialog').count(), 0);
	} finally {
		release();
		await page.unrouteAll({ behavior: 'wait' });
	}
}

async function changedClipboard(page: Page, url: string, mount: string) {
	const { grid, dialog, choose } = palette(page);
	await page.goto(url + '/browse?path=perf/Work');
	await grid.getByText('First.txt', { exact: true }).click();
	await choose('copy', 'Copy');
	await dialog.waitFor({ state: 'hidden' });
	await choose('review', 'Review');
	await grid.getByText('Version.txt', { exact: true }).waitFor();
	await choose('paste', 'Paste');
	await dialog.getByText('First.txt', { exact: true }).waitFor();
	const { release, requested } = await holdChunk(page, 'src/lib/browse/paste.svelte.ts');
	try {
		await dialog.getByRole('button', { name: 'Paste', exact: true }).click();
		await requested;
		await grid.getByText('Version.txt', { exact: true }).click();
		await choose('copy', 'Copy');
		await dialog.waitFor({ state: 'hidden' });
		release();
		await page.getByText(/The folder or clipboard changed/).waitFor();
		assert.ok(!existsSync(join(mount, 'Review', 'First.txt')));
	} finally {
		release();
		await page.unrouteAll({ behavior: 'wait' });
	}
}

async function staleReview(page: Page, url: string, mount: string) {
	const { dialog, grid, key, choose, cancel } = palette(page);
	const file = join(mount, 'Review', 'Version.txt');
	const trash = dialog.getByRole('button', { name: 'Move to Trash', exact: true });
	await page.goto(url + '/browse?path=perf/Review');
	await grid.getByText('Version.txt', { exact: true }).waitFor();
	await grid.focus();
	await key('Control+a');
	await choose('delete', 'Move to Trash');
	await dialog.getByText('2 items', { exact: true }).waitFor();
	writeFileSync(file, 'New contents since the preview opened');
	await trash.click();
	await dialog
		.getByRole('alert')
		.filter({ hasText: /changed/ })
		.waitFor();
	await cancel();
	assert.equal(readFileSync(file, 'utf8'), 'New contents since the preview opened');
	assert.ok(existsSync(join(mount, 'Review', 'Untouched.txt')));

	await page.reload();
	await grid.getByText('Version.txt', { exact: true }).click();
	await choose('delete', 'Move to Trash');
	await trash.waitFor();
	const entries = '**/api/v1/files';
	const pending = page.waitForRequest(
		(request) => request.method() === 'POST' && new URL(request.url()).pathname === '/api/v1/files'
	);
	let release: () => void = () => {};
	const held = new Promise<void>((resolve) => (release = resolve));
	await page.route(entries, async (route) => {
		if (route.request().method() === 'POST') await held;
		await route.continue();
	});
	try {
		await trash.click();
		await pending;
		await cancel();
	} finally {
		release();
		await page.unrouteAll({ behavior: 'wait' });
	}
	await choose('overview', 'Overview');
	await dialog.waitFor({ state: 'hidden' });
	assert.ok(existsSync(file), 'Escape during verification cancels the pending action');
}

async function largeFolder(page: Page, url: string, mount: string) {
	const { dialog, grid, choose } = palette(page);
	const folder = join(mount, 'Overflow');
	mkdirSync(folder);
	for (let i = 0; i < 10_000; i++) writeFileSync(join(folder, String(i)), '');
	const file = join(folder, 'Needle.txt');
	writeFileSync(file, 'Selected from search');
	const move = join(folder, 'Needle to move.txt');
	writeFileSync(move, 'Move me');
	await page.goto(url + '/browse?path=perf&q=Needle');
	const result = page.getByTitle('Needle.txt', { exact: true });
	await result.click();
	await choose('delete', 'Move to Trash');
	await dialog.getByRole('button', { name: 'Move to Trash', exact: true }).click();
	await result.waitFor({ state: 'hidden' });
	assert.ok(!existsSync(file));
	await page.getByTitle('Needle to move.txt', { exact: true }).click();
	await choose('cut', 'Cut');
	await dialog.waitFor({ state: 'hidden' });
	await choose('delivery', 'Delivery');
	await page.waitForURL(/path=perf(%2F|\/)Delivery/);
	await choose('paste', 'Paste');
	await dialog.getByRole('button', { name: 'Paste', exact: true }).click();
	await grid.getByText('Needle to move.txt', { exact: true }).waitFor();
	assert.equal(readFileSync(join(mount, 'Delivery', 'Needle to move.txt'), 'utf8'), 'Move me');
	assert.ok(!existsSync(move));
	assert.ok(existsSync(join(folder, '9999')));
}

async function memberAccess(
	browser: Browser,
	server: Awaited<ReturnType<typeof startServer>>,
	mount: string
) {
	const { url, credentials } = server;
	const owner = await browser.newContext();
	const member = await browser.newContext();
	const endpoint = url + '/api/v1';
	try {
		const login = await owner.request.post(endpoint + '/auth/login', { data: credentials });
		const token = nonEmptyString(record(await login.json(), 'login').accessToken, 'access token');
		const headers = { Authorization: 'Bearer ' + token };
		const person = {
			displayName: 'Designer',
			role: 'member',
			grants: [{ path: 'perf/Work', level: 'edit' }]
		};
		assert.ok(
			(await owner.request.post(endpoint + '/people/migrate-owner', { headers, data: {} })).ok()
		);
		const create = await owner.request.post(endpoint + '/people', {
			headers,
			data: {
				...person,
				username: 'designer',
				password: credentials.password,
				confirm: credentials.password
			}
		});
		assert.ok(create.ok(), 'create a member with access to Work only');
		const share = await owner.request.post(endpoint + '/shares/people', {
			headers,
			data: { path: 'Vault/Vault notes.txt', level: 'view', recipient: 'designer' }
		});
		assert.ok(share.ok(), 'share one file outside the granted folder');
		assert.ok(
			(
				await member.request.post(endpoint + '/auth/login', {
					data: { username: 'designer', password: credentials.password }
				})
			).ok()
		);
		const page = await member.newPage();
		const { dialog, grid, key, find, choose, input, option, cancel } = palette(page);
		const searches: string[] = [];
		page.on('request', (req) => {
			const target = new URL(req.url());
			if (target.pathname === '/api/v1/search')
				searches.push(target.searchParams.get('path') ?? '');
		});
		await page.goto(url + '/browse?path=perf/Work');
		await grid.getByText('First.txt', { exact: true }).waitFor();
		await find('vault notes', 'Vault notes.txt');
		await dialog.getByText('Containing folder isn’t shared').waitFor();
		await key('Alt+Enter');
		await dialog
			.getByRole('alert')
			.filter({ hasText: /containing folder/ })
			.waitFor();
		await key('Enter');
		const preview = page.getByRole('dialog', { name: 'Quick Look: Vault notes.txt' });
		await preview.waitFor();
		await key('Escape');
		await preview.waitFor({ state: 'hidden' });
		await key('Control+k');
		await input.fill('brief 499');
		await dialog.getByText(/No matches/).waitFor();
		assert.equal(await option('Brief 499.txt').count(), 0);
		assert.ok(
			searches.length && searches.every((path) => path === 'perf/Work'),
			'no searches of sibling or parent locations'
		);
		await cancel();
		await grid.getByText('First.txt', { exact: true }).click();
		await choose('delete', 'Move to Trash');
		await dialog.getByText('First.txt', { exact: true }).waitFor();
		const change = await owner.request.patch(endpoint + '/people/designer', {
			headers,
			data: { ...person, grants: [{ path: 'perf/Work', level: 'view' }] }
		});
		assert.ok(change.ok());
		await dialog.getByRole('button', { name: 'Move to Trash', exact: true }).click();
		await dialog
			.getByRole('alert')
			.filter({ hasText: /permission|read-only|access/ })
			.waitFor();
		assert.equal(readFileSync(join(mount, 'Work', 'First.txt'), 'utf8'), 'First.txt');
		await cancel();
	} finally {
		await member.close();
		await owner.close();
	}
}

export async function verifyCommandPalette(browser: Browser, binary: string) {
	const root = mkdtempSync(join(tmpdir(), 'boxbox-palette-'));
	const mount = join(root, 'Studio');
	const vault = join(root, 'Vault');
	for (const folder of [
		vault,
		join(mount, 'Portfolio', '.draft'),
		join(mount, 'Work'),
		join(mount, 'Review'),
		join(mount, 'Delivery')
	])
		mkdirSync(folder, { recursive: true });
	for (let i = 0; i < 500; i++) {
		const file = join(mount, 'Portfolio', 'Brief ' + String(i).padStart(3, '0') + '.txt');
		writeFileSync(file, 'Draft');
		utimesSync(file, 1_700_000_000, 1_700_000_000);
	}
	writeFileSync(join(mount, 'Portfolio', '.Brief 499.txt'), 'Hidden');
	writeFileSync(join(mount, 'Portfolio', '.draft', 'Brief 499.txt'), 'Hidden');
	for (const name of ['First.txt', 'Second.txt']) writeFileSync(join(mount, 'Work', name), name);
	for (const name of ['Version.txt', 'Untouched.txt'])
		writeFileSync(join(mount, 'Review', name), name);
	writeFileSync(join(vault, 'Vault notes.txt'), 'Shared');
	const server = await startServer(binary, root, mount, 'palette', {
		readOnly: false,
		extraMounts: [{ name: 'Vault', path: vault, readOnly: true }]
	});
	const context = await browser.newContext();
	try {
		const page = await context.newPage();
		const errors: string[] = [];
		page.on('pageerror', (error) => errors.push(error.message));
		assert.ok(
			(
				await context.request.post(server.url + '/api/v1/auth/login', { data: server.credentials })
			).ok()
		);
		await firstOpen(page, server.url);
		await lazyPaletteInput(page, server.url);
		await navigation(page, server.url);
		await touch(browser, server);
		await review(page, server.url, mount);
		await changedClipboard(page, server.url, mount);
		await staleReview(page, server.url, mount);
		await largeFolder(page, server.url, mount);
		assert.deepEqual(errors, []);
		await memberAccess(browser, server, mount);
		console.log(
			'PASS: command palette navigation, touch, reconnect, permissions and selection reviews'
		);
	} finally {
		await context.close();
		await server.stop();
		rmSync(root, { recursive: true, force: true });
	}
}
