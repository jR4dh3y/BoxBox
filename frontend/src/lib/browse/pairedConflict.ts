import { mount, unmount } from 'svelte';
import PairedConflict from '#lib/components/desktop/PairedConflict.svelte';

export function chooseConflict(name: string, copy: string): Promise<'skip' | 'keep' | 'cancel'> {
	return new Promise((resolve) => {
		const dialog = mount(PairedConflict, {
			target: document.body,
			props: {
				name,
				copy,
				choose(choice) {
					void unmount(dialog);
					resolve(choice);
				}
			}
		});
	});
}
