import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { join } from 'node:path';
import type { Browser, Page } from 'playwright';
import { repo } from './common';

function isRecord(value: unknown): value is Record<string, unknown> {
	return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function chunkPath(source: string): string {
	const manifest: unknown = JSON.parse(
		readFileSync(join(repo, 'frontend/.svelte-kit/output/client/.vite/manifest.json'), 'utf8')
	);
	assert.ok(isRecord(manifest));
	const chunk =
		manifest[source] ??
		Object.values(manifest).find((entry) => isRecord(entry) && entry.name === source);
	assert.ok(isRecord(chunk) && typeof chunk.file === 'string', `Missing chunk for ${source}`);
	return chunk.file;
}

type LoadCase = {
	label: string;
	source: string;
	path: string;
	before?: (
		context: Awaited<ReturnType<Browser['newContext']>>,
		url: string,
		accessToken: string
	) => Promise<(() => Promise<void>) | void>;
	enter?: (page: Page) => Promise<void>;
	onBlocked?: (page: Page) => Promise<void>;
	ready: (page: Page) => Promise<void>;
};

const cases: LoadCase[] = [
	{
		label: 'command palette',
		source: 'src/lib/components/CommandPalette.svelte',
		path: '/browse?path=perf',
		enter: (page) => page.getByRole('button', { name: 'Command palette', exact: true }).click(),
		ready: (page) => page.getByRole('dialog', { name: 'Command palette' }).waitFor()
	},
	{
		label: 'grid view',
		source: 'src/lib/components/FileGrid.svelte',
		path: '/browse?path=perf&view=grid',
		ready: (page) => page.locator('[data-file-item="true"]').first().waitFor()
	},
	{
		label: 'wallpaper picker',
		source: 'src/lib/components/settings/wallpaper/WallpaperPickerModal.svelte',
		path: '/browse?path=perf',
		enter: async (page) => {
			await openSection(page, 'Appearance');
			await page.getByRole('button', { name: 'Choose wallpaper', exact: true }).click();
		},
		ready: (page) => page.getByRole('button', { name: /This Server/ }).waitFor()
	},
	{
		label: 'shared links',
		source: 'src/lib/components/settings/ShareLinksSettings.svelte',
		path: '/browse?path=perf',
		enter: (page) => openSection(page, 'Shared links'),
		ready: (page) => page.getByText('No shared links.', { exact: true }).waitFor()
	},
	{
		label: 'share status',
		source: 'shareStatus.svelte',
		path: '/browse?path=perf',
		before: async (context, url, accessToken) => {
			const headers = { Authorization: `Bearer ${accessToken}` };
			const created = await context.request.post(`${url}/api/v1/shares`, {
				headers,
				data: { path: 'perf/File-00000.txt' }
			});
			assert.equal(created.status(), 201);
			const body: unknown = await created.json();
			assert.ok(isRecord(body) && typeof body.id === 'string');
			const id = body.id;
			return async () => {
				await context.request.delete(`${url}/api/v1/shares/${encodeURIComponent(id)}`, { headers });
			};
		},
		enter: async (page) => {
			const header = page.getByRole('columnheader', { name: 'Name' });
			await header.waitFor();
			if ((await page.getByRole('columnheader', { name: 'Shared' }).count()) === 0) {
				await header.click({ button: 'right' });
				await page.getByRole('menuitem', { name: 'Shared', exact: true }).click();
			}
		},
		onBlocked: async (page) => {
			const cell = page
				.locator('[data-file-row="true"][data-file-path="perf/File-00000.txt"] td')
				.last();
			await cell.getByTitle('Could not load share status').waitFor();
			assert.equal((await cell.textContent())?.trim(), '—');
		},
		ready: async (page) => {
			const sharedCell = page
				.locator('[data-file-row="true"][data-file-path="perf/File-00000.txt"] td')
				.last();
			await sharedCell.getByText('Yes', { exact: true }).waitFor();
			const unsharedCell = page
				.locator('[data-file-row="true"][data-file-path="perf/File-00001.txt"] td')
				.last();
			assert.equal((await unsharedCell.textContent())?.trim(), '');
			assert.equal(await page.getByTitle('Could not load share status').count(), 0);
		}
	}
];

async function openSection(page: Page, label: string) {
	await page.getByRole('button', { name: 'Settings', exact: true }).click();
	await page
		.getByRole('navigation', { name: 'Settings sections' })
		.getByRole('button', { name: label, exact: true })
		.click();
}

export async function verifyLazyLoadErrors(
	browser: Browser,
	url: string,
	credentials: { username: string; password: string }
) {
	for (const test of cases) {
		const context = await browser.newContext();
		let cleanup: (() => Promise<void>) | void = undefined;
		try {
			const login = await context.request.post(`${url}/api/v1/auth/login`, { data: credentials });
			assert.equal(login.ok(), true);
			const loginBody: unknown = await login.json();
			assert.ok(isRecord(loginBody) && typeof loginBody.accessToken === 'string');
			cleanup = await test.before?.(context, url, loginBody.accessToken);
			const blockedPath = `**/${chunkPath(test.source)}`;
			let blockedRequests = 0;
			await context.route(blockedPath, (route) => {
				blockedRequests++;
				return route.abort('failed');
			});
			const page = await context.newPage();
			const errors: string[] = [];
			page.on('pageerror', (error) => errors.push(error.message));
			await page.goto(`${url}${test.path}`);
			if (test.enter) {
				await page.waitForLoadState('networkidle');
				assert.equal(blockedRequests, 0, `${test.label}: chunk must stay lazy before use`);
			}
			await test.enter?.(page);
			const alert = page
				.getByRole('alert')
				.filter({ hasText: `Could not load the ${test.label}.` });
			await alert.waitFor({ timeout: 5000 });
			assert.ok(blockedRequests > 0, `${test.label}: the component request must be blocked`);
			await test.onBlocked?.(page);
			await context.unroute(blockedPath);
			await Promise.all([
				page.waitForEvent('domcontentloaded'),
				alert.getByRole('button', { name: 'Reload', exact: true }).click()
			]);
			await test.enter?.(page);
			await test.ready(page);
			assert.equal(page.url(), `${url}${test.path}`, 'reload preserves the current location');
			assert.equal(await alert.count(), 0, 'successful recovery removes the error');
			assert.deepEqual(errors, [], 'component failures are handled without uncaught errors');
		} finally {
			await cleanup?.();
			await context.close();
		}
	}
	console.log(
		'PASS: failed palette, grid, wallpaper, shared-link and share-status chunks show errors and recover on reload'
	);
}
