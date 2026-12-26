// Checks the phone layout (#309): touch selection, item menus, sorting and paste on a phone.
import assert from 'node:assert/strict';
import { mkdtempSync, mkdirSync, writeFileSync, rmSync, existsSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import {
	chromium,
	devices,
	type Browser,
	type BrowserContextOptions,
	type Locator,
	type Page
} from 'playwright';
import { startServer } from './perf/server';

const root = mkdtempSync(join(tmpdir(), 'boxbox-mobile-'));
const mount = join(root, 'mount');
const shots = join(import.meta.dir, '../../build');
let server: Awaited<ReturnType<typeof startServer>> | undefined;
let browser: Browser | undefined;

async function open(options: BrowserContextOptions, view: 'list' | 'grid') {
	if (!server || !browser) throw new Error('not started');
	const context = await browser.newContext(options);
	await context.request.post(`${server.url}/api/v1/auth/login`, { data: server.credentials });
	const page = await context.newPage();
	const errors: string[] = [];
	page.on('pageerror', (error) => errors.push(error.message));
	await page.goto(`${server.url}/browse?path=perf&view=${view}`);
	await page.locator('[data-file-path="perf/report.txt"]').waitFor();
	return { context, page, errors };
}

/** A finger resting on `target`; Playwright's touchscreen only taps. */
async function longPress(page: Page, target: Locator) {
	const box = await target.boundingBox();
	assert.ok(box, 'target is laid out');
	const point = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
	const session = await page.context().newCDPSession(page);
	await session.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [point] });
	await page.waitForTimeout(700);
	await session.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] });
	await session.detach();
}

const row = (page: Page, name: string) => page.locator(`[data-file-path="perf/${name}"]`);
const selected = async (page: Page, name: string) =>
	(await row(page, name).getAttribute('aria-selected')) === 'true';

try {
	mkdirSync(join(mount, 'Photos'), { recursive: true });
	writeFileSync(join(mount, 'report.txt'), 'hello\n');
	writeFileSync(join(mount, 'notes.md'), '# notes\n');
	writeFileSync(join(mount, 'old.log'), 'old\n');
	server = await startServer(join(import.meta.dir, '../../dist/boxbox'), root, mount, 'mobile', {
		readOnly: false
	});
	browser = await chromium.launch({ headless: true });

	for (const view of ['list', 'grid'] as const) {
		const { context, page, errors } = await open(devices['iPhone 13'], view);
		assert.equal(await page.evaluate(() => matchMedia('(pointer: coarse)').matches), true);
		assert.equal(await page.getByRole('checkbox').count(), 0, `${view}: no checkboxes on touch`);

		// A folder's ⋯ opens its menu instead of the folder, and selects nothing.
		await page.getByRole('button', { name: 'More actions for Photos' }).tap();
		await page.getByRole('menuitem', { name: 'Share folder…' }).waitFor();
		assert.match(page.url(), /path=perf(&|$)/, `${view}: tapping ⋯ must not open the folder`);
		assert.equal(await selected(page, 'Photos'), false);
		const box = await page.getByRole('menu').boundingBox();
		const viewport = page.viewportSize();
		assert.ok(box && viewport && box.x >= 0 && box.x + box.width <= viewport.width);
		await page.keyboard.press('Escape');
		await page.getByRole('menu').waitFor({ state: 'detached' });

		// A long press starts selecting: the toolbar becomes the count, the status bar the actions.
		await longPress(page, row(page, 'report.txt'));
		await page.getByText('1 selected').waitFor();
		assert.equal(await selected(page, 'report.txt'), true);
		await page.getByRole('toolbar', { name: 'Selected items' }).waitFor();
		assert.equal(await page.getByRole('button', { name: 'Cancel selection' }).isVisible(), true);
		// Taps now pick and unpick instead of opening.
		await row(page, 'notes.md').tap();
		await page.getByText('2 selected').waitFor();
		await row(page, 'Photos').tap();
		await page.getByText('3 selected').waitFor();
		assert.match(page.url(), /path=perf(&|$)/, `${view}: a tap while selecting must not open`);
		await row(page, 'Photos').tap();
		await page.getByText('2 selected').waitFor();
		await page.screenshot({ path: join(shots, `mobile-select-${view}.png`) });
		await page.getByRole('button', { name: 'Select all' }).tap();
		await page.getByText('4 selected').waitFor();
		await page.getByRole('button', { name: 'Cancel selection' }).tap();
		await page.getByRole('button', { name: 'Cancel selection' }).waitFor({ state: 'detached' });
		assert.equal(await selected(page, 'report.txt'), false);

		// ⋯ → Select does what a long press does; Share on the bar makes a link.
		await page.getByRole('button', { name: 'More actions for report.txt' }).tap();
		await page.getByRole('menuitem', { name: 'Select' }).tap();
		await page.getByText('1 selected').waitFor();
		await page.getByRole('toolbar', { name: 'Selected items' }).getByText('Share').tap();
		await page.getByRole('tab', { name: 'Link', exact: true }).tap();
		await page.getByRole('button', { name: 'Create link', exact: true }).tap();
		await page.getByRole('button', { name: 'Copy link' }).first().waitFor();
		await page.getByRole('dialog').getByRole('button', { name: 'Close' }).tap();
		await page.getByRole('button', { name: 'Cancel selection' }).tap();

		// A plain tap opens a folder.
		await row(page, 'Photos').tap();
		await page.getByRole('button', { name: 'Edit location' }).getByText('Photos').waitFor();
		assert.deepEqual(errors, []);
		await context.close();
	}

	{
		// One column with no sideways scroll; sort from a menu; copy from the bar, paste from +.
		const { context, page, errors } = await open(devices['iPhone 13'], 'list');
		assert.ok(
			await page.locator('.file-surface').evaluate((node) => node.scrollWidth <= node.clientWidth),
			'the list fits the screen'
		);
		assert.equal(await page.getByRole('columnheader').count(), 1);
		assert.equal(await page.getByTitle('Forward').isVisible(), false);
		assert.equal(await page.getByTitle('Details (F11)').isVisible(), false);
		await page.getByRole('button', { name: /^Sort by/ }).tap();
		await page.getByRole('menuitem', { name: 'Size' }).tap();
		await page.getByRole('button', { name: 'Sort by size' }).waitFor();

		await longPress(page, row(page, 'report.txt'));
		await page.getByText('1 selected').waitFor();
		await page.getByRole('toolbar', { name: 'Selected items' }).getByText('Copy').tap();
		await page.getByText('Copied 1 item').waitFor();
		await page.getByRole('button', { name: 'Cancel selection' }).waitFor({ state: 'detached' });
		await row(page, 'Photos').tap();
		await page.getByRole('button', { name: 'Edit location' }).getByText('Photos').waitFor();
		await page.getByTitle('New or upload').tap();
		await page.getByRole('menuitem', { name: 'Paste' }).tap();
		await page.locator('[data-file-path="perf/Photos/report.txt"]').waitFor();

		// Delete from the bar, after the usual confirmation.
		await page.goBack();
		await longPress(page, row(page, 'old.log'));
		await page.getByRole('toolbar', { name: 'Selected items' }).getByText('Delete').tap();
		await page.getByRole('dialog').getByRole('button', { name: 'Delete' }).tap();
		await row(page, 'old.log').waitFor({ state: 'detached' });
		assert.equal(existsSync(join(mount, 'old.log')), false);
		await page.getByRole('button', { name: 'Cancel selection' }).waitFor({ state: 'detached' });
		assert.deepEqual(errors, []);
		await context.close();
	}

	// A mouse keeps the desktop rows: checkboxes, no ⋯, the full table, and right-click.
	const { context, page } = await open({ viewport: { width: 1280, height: 800 } }, 'list');
	assert.equal(
		await page.getByRole('button', { name: 'More actions for report.txt' }).isVisible(),
		false
	);
	assert.ok((await page.getByRole('checkbox').count()) > 0, 'a mouse keeps its checkboxes');
	assert.equal(await page.getByRole('columnheader').count(), 4, 'a wide pane keeps the table');
	assert.equal(await page.getByTitle('Forward').isVisible(), true);
	await row(page, 'report.txt').click();
	assert.equal(await page.getByRole('toolbar', { name: 'Selected items' }).count(), 0);
	await row(page, 'report.txt').click({ button: 'right' });
	await page.getByRole('menuitem', { name: 'Share file…' }).waitFor();
	assert.equal(await page.getByRole('menuitem', { name: 'Select', exact: true }).count(), 0);
	await context.close();
	console.log('mobile layout: ok');
} finally {
	await browser?.close();
	await server?.stop();
	rmSync(root, { recursive: true, force: true });
}
