import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { describe, test } from 'node:test';
import { array, record, string } from '#lib/api/parse.js';
import { desktopDownloads } from './desktopDownloads';

const releases = 'https://github.com/jR4dh3y/BoxBox/releases';
const latest = {
	windows: `${releases}/latest/download/boxbox-desktop-windows-amd64.zip`,
	linux: `${releases}/latest/download/boxbox-desktop-x86_64.AppImage`,
	release: `${releases}/latest`
};

describe('desktop downloads', () => {
	test('a release server gets the desktop app of the same release', () => {
		// The names v0.5.0 published.
		assert.deepEqual(desktopDownloads('v0.5.0'), {
			windows: `${releases}/download/v0.5.0/boxbox-desktop-v0.5.0-windows-amd64.zip`,
			linux: `${releases}/download/v0.5.0/boxbox-desktop-v0.5.0-x86_64.AppImage`,
			release: `${releases}/tag/v0.5.0`
		});
		assert.equal(
			desktopDownloads('v0.6.0-rc.1').linux,
			`${releases}/download/v0.6.0-rc.1/boxbox-desktop-v0.6.0-rc.1-x86_64.AppImage`,
			'a prerelease is published too'
		);
		assert.equal(
			desktopDownloads('v0.5.0-dirty').windows,
			`${releases}/download/v0.5.0/boxbox-desktop-v0.5.0-windows-amd64.zip`,
			'a modified build of a release still matches it'
		);
	});

	test('a dev or unknown server gets the latest release', () => {
		for (const version of [
			'v0.5.0-5-g7d06b2df',
			'v0.5.0-5-g7d06b2df-dirty',
			'v0.6.0-rc.1-3-gabc1234',
			// An unstamped `go build`.
			'dev',
			// Not a tag the release workflows publish.
			'pr-342-preview',
			'7d06b2df',
			null
		]) {
			assert.deepEqual(desktopDownloads(version), latest, String(version));
		}
	});

	test('the latest files are the copies the release workflows publish', () => {
		const workflows = ['docker-publish.yml', 'appimages.yml'].map(workflow).join('\n');
		for (const url of [latest.windows, latest.linux]) {
			const name = url.slice(url.lastIndexOf('/') + 1);
			assert.ok(workflows.includes(name), `${name} is published`);
		}
	});

	test('a release is public with both files before its server image is tagged', () => {
		const jobs = record(
			record(Bun.YAML.parse(workflow('docker-publish.yml')), 'workflow').jobs,
			'jobs'
		);
		const needs = (job: string): string[] => {
			const value = record(jobs[job], job).needs;
			return typeof value === 'string'
				? [value]
				: array(value ?? [], job).map((n) => string(n, job));
		};
		const after = (job: string, earlier: string): boolean =>
			needs(job).some((need) => need === earlier || after(need, earlier));
		// `publish` tags the image, `github-release` makes the release public.
		assert.ok(after('publish', 'github-release'));
		for (const files of ['package-windows', 'appimages']) {
			assert.ok(after('github-release', files), files);
		}
	});
});

function workflow(name: string): string {
	return readFileSync(new URL(`../../../../.github/workflows/${name}`, import.meta.url), 'utf8');
}
