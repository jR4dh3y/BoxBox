<script lang="ts">
	import type { PaletteProps } from '#lib/browse/palette/palette.svelte.js';
	export type BrowsePanel =
		'palette' | 'offline' | 'pattern' | 'shortcuts' | 'general' | 'connections' | null;
	import type { BrowseActions } from '#lib/browse/actions.svelte.js';
	import type { BrowseData } from '#lib/browse/data.svelte.js';
	import type { useFileActions } from '#lib/browse/fileActions.svelte.js';
	import type { DropQuestion } from '#lib/browse/fileDrop.js';
	import { specialEmblem, type FolderAppearance } from '#lib/browse/folderLooks.js';
	import type { HoverCards } from '#lib/browse/hoverCards.svelte.js';
	import type { HistoryPlace } from '#lib/browse/location.svelte.js';
	import type { Place, PlaceAction } from '#lib/browse/placeMenu.js';
	import type { BrowseSelection } from '#lib/browse/selection.svelte.js';
	import { holdRecentWhile } from '#lib/browse/recentHold.svelte.js';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { shelfStore } from '#lib/stores/shelf.svelte.js';
	import LoadError from './LoadError.svelte';

	let {
		actions,
		files,
		appearance,
		data,
		focused,
		hasOpenDialog,
		closeDialogs,
		hover,
		location,
		locationLabel,
		places,
		selection,
		placeLabel,
		dropQuestion,
		placeMenu,
		historyMenu,
		sidebarOpen,
		runPlaceAction,
		onCloseDrop,
		onClosePlace,
		onCloseHistory,
		panel = $bindable(),
		initialQuery,
		selectedItems,
		catalog,
		lastPattern,
		rememberPattern
	}: {
		actions: BrowseActions | null;
		files: ReturnType<typeof useFileActions>;
		appearance: (path: string) => FolderAppearance;
		data: BrowseData;
		focused: boolean;
		hasOpenDialog: boolean;
		closeDialogs: () => void;
		hover: HoverCards;
		location: PaletteProps['location'];
		initialQuery: string;
		selectedItems: PaletteProps['selectedItems'];
		catalog?: PaletteProps['catalog'];
		locationLabel: (path: string) => string;
		places: ReadonlySet<string>;
		selection: BrowseSelection;
		placeLabel: (path: string) => string;
		dropQuestion: DropQuestion | null;
		placeMenu: { x: number; y: number; place: Place } | null;
		historyMenu: { x: number; y: number; places: HistoryPlace[] } | null;
		sidebarOpen: boolean;
		runPlaceAction: (place: Place, action: PlaceAction) => Promise<void>;
		onCloseDrop: () => void;
		onClosePlace: () => void;
		onCloseHistory: () => void;
		panel: BrowsePanel;
		lastPattern: string;
		rememberPattern: (pattern: string) => void;
	} = $props();

	holdRecentWhile(
		() => actions?.previewFile != null && focused && location.place.kind === 'recent'
	);

	function closePanel() {
		panel = null;
	}

	function closeMenus() {
		onCloseDrop();
		onClosePlace();
		onCloseHistory();
	}
</script>

{#if actions?.previewFile && focused}
	{#await import('#lib/components/quick-look/QuickLook.svelte') then { default: QuickLook }}
		<QuickLook
			file={actions.previewFile}
			items={data.displayItems.some((item) => item.path === actions?.previewFile?.path)
				? data.displayItems
				: [actions.previewFile]}
			onselect={actions.quickLookSelect}
			onopenfolder={actions.quickLookOpenFolder}
			onfilesaved={actions.fileSaved}
			onclose={actions.closePreview}
		/>
	{:catch}
		<LoadError label="Quick Look" onClose={actions.closePreview} />
	{/await}
{/if}

{#if actions && hasOpenDialog}
	{#await import('#lib/components/BrowseDialogs.svelte') then { default: BrowseDialogs }}
		<BrowseDialogs
			createDialog={actions.createDialog}
			deleteDialog={actions.deleteDialog}
			onCreateNameChange={actions.setCreateName}
			onCreateConfirm={() => void actions.confirmCreate()}
			onDeleteConfirm={() => void actions.confirmDelete()}
			onCloseCreate={actions.closeCreate}
			onCloseDelete={actions.closeDelete}
		/>
	{:catch}
		<LoadError label="dialog" onClose={closeDialogs} />
	{/await}
{/if}

{#if actions?.openWithFile}
	{#await import('./desktop/OpenWithDialog.svelte') then { default: OpenWithDialog }}<OpenWithDialog
			open
			path={actions.openWithFile.path}
			onclose={actions.closeOpenWith}
		/>{/await}
{/if}

{#if actions?.propertiesItems}
	{@const items = actions.propertiesItems}
	{#await import('#lib/components/PropertiesDialog.svelte') then { default: PropertiesDialog }}
		<PropertiesDialog {items} {locationLabel} onclose={actions.closeProperties} />
	{:catch}
		<LoadError label="Properties" onClose={actions.closeProperties} />
	{/await}
{/if}

{#if dropQuestion || placeMenu || historyMenu}
	{#await import('./BrowseMenus.svelte') then { default: BrowseMenus }}
		<BrowseMenus
			{dropQuestion}
			{placeMenu}
			{historyMenu}
			aboveSidebar={sidebarOpen}
			canPaste={files.canPaste}
			{placeLabel}
			onTransfer={(action, items, destination) =>
				void files.paste.transfer(action, items, destination)}
			onLink={(items, destination) => void files.linkHere(items, destination)}
			onPlaceAction={(place, action) => void runPlaceAction(place, action)}
			onTravel={location.travelTo}
			{onCloseDrop}
			{onClosePlace}
			{onCloseHistory}
		/>
	{:catch}
		<LoadError label="menu" onClose={closeMenus} />
	{/await}
{/if}

{#if panel === 'palette' && focused}
	{#await import('./CommandPalette.svelte') then { default: CommandPalette }}
		<CommandPalette
			{initialQuery}
			{data}
			{location}
			{files}
			{selectedItems}
			{catalog}
			onSettings={() => (panel = 'general')}
			onShortcuts={() => (panel = 'shortcuts')}
			onClose={closePanel}
		/>
	{:catch}
		<LoadError label="command palette" onClose={closePanel} />
	{/await}
{/if}

{#if panel === 'shortcuts'}
	{#await import('#lib/components/KeyboardShortcutsDialog.svelte') then { default: KeyboardShortcutsDialog }}
		<KeyboardShortcutsDialog onclose={closePanel} />
	{:catch}
		<LoadError label="keyboard shortcuts" onClose={closePanel} />
	{/await}
{/if}

{#if panel === 'pattern'}
	{#await Promise.all( [import('#lib/components/SelectPatternDialog.svelte'), import('#lib/browse/selectPattern.js')] ) then [{ default: SelectPatternDialog }, { pathsMatching }]}
		<SelectPatternDialog
			initial={lastPattern}
			onselect={(pattern) => {
				const matched = pathsMatching(data.displayItems, pattern);
				if (matched.size > 0) {
					rememberPattern(pattern);
					selection.set(matched);
				}
				return matched.size;
			}}
			onclose={closePanel}
		/>
	{:catch}
		<LoadError label="Select by Pattern" onClose={closePanel} />
	{/await}
{/if}

{#if hover.cards?.drive.state.kind === 'shown'}
	{@const card = hover.cards.drive.state}
	{#await import('#lib/components/DriveHoverCard.svelte') then { default: DriveHoverCard }}
		<DriveHoverCard {card} />
	{/await}
{/if}

{#if hover.cards?.place.state.kind === 'shown'}
	{@const card = hover.cards.place.state}
	{#await import('#lib/components/PlaceHoverCard.svelte') then { default: PlaceHoverCard }}
		<PlaceHoverCard {card} />
	{/await}
{/if}

{#if hover.cards?.file.state.kind === 'shown'}
	{@const card = hover.cards.file.state}
	{#await import('#lib/components/FileHoverCard.svelte') then { default: FileHoverCard }}
		<FileHoverCard {card} {appearance} />
	{/await}
{/if}

{#if actions?.customizeFolder}
	{@const folder = actions.customizeFolder}
	{#await import('#lib/components/FolderCustomizeDialog.svelte') then { default: FolderCustomizeDialog }}
		<FolderCustomizeDialog
			{folder}
			own={specialEmblem(folder.path, places)}
			onclose={actions.closeCustomize}
		/>
	{:catch}
		<LoadError label="Customize Folder" onClose={actions.closeCustomize} />
	{/await}
{/if}

{#if panel === 'general' || panel === 'connections'}
	{@const settingsSection = panel}
	{#await import('#lib/components/settings/SettingsModal.svelte') then { default: SettingsModal }}
		<SettingsModal
			initialSection={settingsSection}
			onclose={closePanel}
			onopenpath={(path) => location.navigate(path)}
		/>
	{:catch}
		<LoadError label="settings" onClose={closePanel} />
	{/await}
{/if}

{#if actions?.shareItem}
	{#await import('#lib/components/ShareModal.svelte') then { default: ShareModal }}
		<ShareModal
			open
			item={actions.shareItem}
			readOnly={data.isReadOnly}
			onclose={actions.closeShare}
		/>
	{:catch}
		<LoadError label="share window" onClose={actions.closeShare} />
	{/await}
{/if}

{#if actions?.permanentDeleteDialog.open}
	{#await import('#lib/components/ui/index.js') then { Button, Modal }}
		<Modal open title="Delete permanently?" onclose={actions.closePermanentDelete}>
			<div class="flex flex-col gap-2 text-sm text-text-primary">
				<p class="m-0">
					Recovery in Trash is unavailable for {actions.permanentDeleteDialog.items.length} item{actions
						.permanentDeleteDialog.items.length === 1
						? ''
						: 's'}:
				</p>
				<ul class="m-0 list-disc space-y-1 pl-5 text-xs text-text-secondary">
					{#each actions.permanentDeleteDialog.reasons as reason, idx (`${idx}:${reason}`)}
						<li>{reason}</li>
					{/each}
				</ul>
				<p class="m-0 text-xs text-text-muted">Permanent deletion cannot be undone.</p>
			</div>
			{#snippet footer()}
				<Button variant="secondary" size="sm" onclick={actions.closePermanentDelete}>Cancel</Button>
				<Button variant="danger" size="sm" onclick={() => void actions.confirmPermanentDelete()}>
					Delete permanently ({actions.permanentDeleteDialog.items.length})
				</Button>
			{/snippet}
		</Modal>
	{/await}
{/if}

{#if focused && !isLocalDesktop() && shelfStore.open}
	{#await import('#lib/components/FileShelfTray.svelte') then { default: FileShelfTray }}
		<FileShelfTray
			currentFolder={location.place.kind === 'folder' ? location.path : ''}
			currentReadOnly={data.isReadOnly}
			onShareItem={(item) =>
				actions?.openShare({
					name: item.name,
					path: item.path,
					size: item.size,
					isDir: item.isDir,
					modTime: '',
					permissions: ''
				})}
		/>
	{/await}
{/if}
