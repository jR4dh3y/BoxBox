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

test('folder advice uses the checked identity and only offers a writable configuration for writable folders', () => {
	const denied = driveAdvice({ ...server, pathStatus: 'permission_denied', inContainer: true });
	assert.match(denied.hint, /uid 10001/);
	assert.equal(denied.preview, undefined);
	assert.equal(driveAdvice({ ...server, pathStatus: 'read_only' }).preview, undefined);
	assert.equal(
		driveAdvice({ ...server, pathStatus: 'available' }).preview?.text,
		server.configPreview
	);
});
