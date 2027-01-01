import assert from 'node:assert/strict';
import { test } from 'node:test';
import { driveAdvice } from './driveCheck';

const server = {
	checkedAs: 'uid 10001',
	inContainer: false,
	composePreview: 'services: {}',
	configPreview: 'mount_points: []'
};

test('missing folders only offer bind help inside Docker', () => {
	assert.equal(driveAdvice({ ...server, pathStatus: 'unavailable' }).preview, undefined);
	const docker = driveAdvice({ ...server, inContainer: true, pathStatus: 'unavailable' });
	assert.equal(docker.preview?.text, server.composePreview);
});

test('permission advice identifies who needs access without offering a configuration', () => {
	const denied = driveAdvice({ ...server, pathStatus: 'permission_denied', inContainer: true });
	assert.match(denied.hint, /uid 10001/);
	assert.equal(denied.preview, undefined);
});

for (const pathStatus of ['available', 'read_only'] as const) {
	for (const readOnly of [false, true]) {
		test(`${pathStatus} folders preserve read_only: ${readOnly} and require a restart`, () => {
			const configPreview = `mount_points:\n  - name: Photos\n    read_only: ${readOnly}`;
			const advice = driveAdvice({ ...server, inContainer: true, pathStatus, configPreview });
			assert.deepEqual(advice.preview, { label: 'config.yaml', text: configPreview });
			assert.match(advice.hint, /restart BoxBox/);
			assert.doesNotMatch(advice.hint, /rescan/i);
		});
	}
}
