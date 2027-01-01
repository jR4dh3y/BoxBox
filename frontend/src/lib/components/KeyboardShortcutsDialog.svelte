<script lang="ts">
	import Modal from './ui/Modal.svelte';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	let { onclose }: { onclose: () => void } = $props();
	// The keys `fileShortcuts.ts`, `cursor.ts` and the views bind; keep them in step.
	const groups = [
		{
			title: 'Files and selection',
			shortcuts: [
				['Arrow keys', 'Move and select'],
				['Shift + arrows', 'Extend selection'],
				['Ctrl/Cmd + arrows', 'Move without selecting'],
				['Space', 'Quick Look'],
				['Ctrl/Cmd + Space', 'Select or deselect'],
				['Home · End', 'First · last item'],
				['Page Up · Page Down', 'Move a screen'],
				['Ctrl/Cmd + click', 'Select or deselect'],
				['Drag on empty space', 'Select a rectangle; Ctrl or Shift adds'],
				['Shift · Ctrl/Cmd + Shift + click', 'Select · add a range'],
				['Type a name', 'Jump to it'],
				['Menu · Shift + F10', 'Context menu'],
				['Ctrl/Cmd + A', 'Select all'],
				['Escape', 'Clear selection or close a dialog'],
				['Enter', 'Open selected item'],
				['Alt + Enter', 'Properties of the selection'],
				['Ctrl/Cmd + C · X · V', 'Copy · Cut · Paste'],
				['Ctrl/Cmd + Shift + N · E', 'New folder · New file'],
				['Ctrl/Cmd + K in a name prompt', 'Switch file command'],
				['F2', 'Rename in place'],
				['Delete', 'Trash locally; delete on a web server'],
				['Ctrl/Cmd + S', 'Select by pattern, such as *.jpg'],
				['Drag', 'Move to a folder; copy to another server'],
				['Ctrl · Shift + Drag', 'Copy · Move'],
				['Alt + Drag', 'Ask whether to move or copy'],
				['Rest a drag on a folder', 'Open it'],
				['Ctrl/Cmd + I', 'Invert selection']
			]
		},
		{
			title: 'Browse',
			shortcuts: [
				['Ctrl/Cmd + K', 'Open the command palette'],
				['Alt + Enter in the palette', 'Show a result in its folder'],
				['Ctrl/Cmd + L', 'Edit location'],
				['Ctrl/Cmd + F', 'Search this folder'],
				['Alt + Left · Right', 'Back · Forward'],
				['Right-click Back · Forward', 'Places in history'],
				['Middle-click a folder', 'Open it in a new tab'],
				['Ctrl/Cmd + plus · minus · 0', 'Zoom in · out · reset'],
				['Ctrl/Cmd + wheel', 'Zoom'],
				['F11', 'Show or hide Details'],
				['F1', 'Show keyboard shortcuts']
			]
		},
		...(isLocalDesktop()
			? [
					{
						title: 'Desktop',
						shortcuts: [
							['Ctrl/Cmd + Z', 'Undo the last rename or move to Trash'],
							['Drag · Ctrl + Drag', 'Move · Copy to a folder or pane'],
							['Ctrl/Cmd + Shift + O', 'Connections']
						]
					}
				]
			: [])
	];
</script>

<Modal open title="Keyboard shortcuts" size="lg" {onclose}>
	<div class="grid items-start gap-3 text-xs md:grid-cols-2">
		{#each groups as group (group.title)}
			<div class="min-w-0 rounded-xl bg-surface-primary px-3 py-2.5">
				<table class="w-full border-collapse">
					<caption class="pb-1.5 text-left text-[13px] font-medium text-text-primary">
						{group.title}
					</caption>
					<tbody>
						{#each group.shortcuts as [keys, description] (keys)}
							<tr class="border-t border-border-secondary">
								<th scope="row" class="w-[46%] py-2 pr-3 text-left font-normal">
									<kbd
										class="rounded bg-surface-elevated box-decoration-clone px-1.5 py-0.5 font-sans leading-5 text-text-primary"
									>
										{keys}
									</kbd>
								</th>
								<td class="py-1.5 text-text-secondary">{description}</td>
							</tr>
						{/each}
					</tbody>
				</table>
			</div>
		{/each}
	</div>
</Modal>
