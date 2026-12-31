import assert from 'node:assert/strict';
import { mkdirSync, mkdtempSync, readdirSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import type { Browser } from 'playwright';
import { nonEmptyString, record } from '../../src/lib/api/parse';
import { startServer } from './server';

export async function verifyLibrary(browser: Browser, binary: string) {
	const root = mkdtempSync(join(tmpdir(), 'boxbox-library-'));
	const mount = join(root, 'mount');
	mkdirSync(mount);
	for (const name of ['alpha', 'bravo'])
		writeFileSync(join(mount, name + '.txt'), 'milestone ticket');
	writeFileSync(
		join(mount, 'ticket.png'),
		Buffer.from(
			'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=',
			'base64'
		)
	);
	const server = await startServer(binary, root, mount, 'library', {
		readOnly: false,
		owner: true
	});
	const context = await browser.newContext();
	try {
		const page = await context.newPage();
		const errors: string[] = [];
		page.on('pageerror', (error) => errors.push(error.message));
		const { url, credentials } = server;
		const login = await context.request.post(url + '/api/v1/auth/login', { data: credentials });
		const token = nonEmptyString(record(await login.json(), 'login').accessToken, 'token');
		const post = async (path: string, data: object) => {
			const response = await context.request.post(url + '/api/v1/' + path, {
				data,
				headers: { Authorization: 'Bearer ' + token }
			});
			assert.equal(response.status(), 201, await response.text());
		};
		await post('catalog/folders', { path: 'perf' });
		await post('collections', { name: 'My picks', paths: ['perf/alpha.txt', 'perf/ticket.png'] });
		const text = (value: string) => page.getByText(value, { exact: true });
		const button = (name: string) => page.getByRole('button', { name, exact: true });
		const folder = url + '/browse?path=perf';
		await page.goto(folder);
		await text('alpha.txt').waitFor();
		await text('Gallery').click();
		await text('1 item').waitFor();
		await button('Save as smart folder').click();
		await page.getByRole('dialog').getByRole('textbox').first().fill('Tickets');
		await button('Save').click();
		await page.waitForURL((location) => location.searchParams.get('page') === 'smart-folder');
		await page.getByRole('tab', { name: 'Photos 1' }).waitFor();
		await text('Library').click();
		await text('Tickets').waitFor();
		await text('My picks').click();
		await text('alpha.txt').waitFor();
		await page.goto(folder);
		await page.getByRole('searchbox', { name: 'Search' }).fill('ticket');
		await text('3 results').waitFor();
		await page.getByRole('tab', { name: 'Documents 2' }).click();
		assert.equal(await page.getByRole('option').count(), 2);
		assert.match(await page.getByRole('listbox').innerText(), /milestone ticket/);
		await page.goto(folder);
		await text('alpha.txt').waitFor();
		await page.keyboard.press('Control+a');
		await page.keyboard.press('F2');
		await button('Number').click();
		await button('Rename 3').click();
		await page.getByRole('dialog').waitFor({ state: 'hidden' });
		assert.deepEqual(
			readdirSync(mount)
				.sort()
				.map((name) => name.replace(/\d{3}\./, '.')),
			['alpha.txt', 'bravo.txt', 'ticket.png']
		);
		assert.ok(readdirSync(mount).every((name) => /\d{3}\./.test(name)));
		await text('Library').click();
		await text('My picks').click();
		await page
			.getByText(/^alpha\d{3}\.txt/)
			.first()
			.waitFor();
		await page.getByTitle('Settings', { exact: true }).click();
		await page
			.getByRole('navigation', { name: 'Settings sections' })
			.getByRole('button', { name: 'Search' })
			.click();
		await text('Processing').click();
		await page.setViewportSize({ width: 360, height: 800 });
		await text('Pause processing').first().waitFor();
		assert.equal(
			await page.getByRole('dialog').evaluate((dialog) => dialog.scrollWidth <= dialog.clientWidth),
			true
		);
		assert.deepEqual(errors, []);
		console.log(
			'PASS: gallery, saved views, content search, bulk rename and mobile processing settings'
		);
	} finally {
		await context.close();
		await server.stop();
		rmSync(root, { recursive: true, force: true });
	}
}
