import assert from 'node:assert/strict';
import { test } from 'node:test';
import type { FileInfo } from '#lib/api/files.js';
import { isTemplateAction, parseTemplateAction, templateAction, templatesIn } from './templates';

function entry(name: string, isDir = false): FileInfo {
	return {
		name,
		path: `home/Templates/${name}`,
		isDir,
		size: 0,
		modTime: '2026-01-01T00:00:00Z',
		permissions: '-rw-r--r--'
	};
}

test('templates leave out dotfiles, sort without regard to case and drop file extensions', () => {
	const templates = templatesIn([
		entry('report.odt'),
		entry('.hidden.txt'),
		entry('Budget.ods'),
		entry('project.v2', true),
		entry('archive.tar.gz')
	]);
	assert.deepEqual(
		templates.map((template) => template.label),
		['archive.tar', 'Budget', 'project.v2', 'report']
	);
	assert.deepEqual(templates[2], {
		path: 'home/Templates/project.v2',
		isDir: true,
		label: 'project.v2'
	});
});

test('a template action names the template and nothing else parses as one', () => {
	const [folder] = templatesIn([entry('a b:c', true)]);
	const id = templateAction(folder);
	assert.deepEqual(parseTemplateAction(id), { path: 'home/Templates/a b:c', isDir: true });
	assert.equal(isTemplateAction(id), true);
	for (const other of ['new-file', 'template:', 'template:file:', 'template:link:a'])
		assert.equal(parseTemplateAction(other), null, other);
});
