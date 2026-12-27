import type { MissingDriveDiagnostic } from '#lib/api/storage.js';

export function driveAdvice(
	result: Pick<
		MissingDriveDiagnostic,
		'pathStatus' | 'checkedAs' | 'inContainer' | 'composePreview' | 'configPreview'
	>
) {
	switch (result.pathStatus) {
		case 'permission_denied':
			return {
				hint: `Grant read access to ${result.checkedAs}, including access through parent folders.`
			};
		case 'unavailable':
			if (result.inContainer) {
				return {
					hint: 'Check the Docker bind mount, then recreate the container.',
					preview: { label: 'Docker Compose', text: result.composePreview }
				};
			}
			return { hint: 'Check the folder path and make sure the drive is mounted.' };
		case 'read_only':
		case 'available':
			return {
				hint: 'Add this folder to config.yaml, then restart BoxBox.',
				preview: { label: 'config.yaml', text: result.configPreview }
			};
	}
}
