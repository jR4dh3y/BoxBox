<script lang="ts">
	import { tick, untrack } from 'svelte';
	import { Pencil } from 'lucide-svelte';
	import type { SetupErrorField, SetupFieldError } from '#lib/api/setup.js';
	import { avatarFor } from '#lib/onboarding/avatar.js';
	import { shakeElement } from '#lib/utils/shake.js';
	import PersonAvatar from './PersonAvatar.svelte';
	import AvatarPickerGrid from './AvatarPickerGrid.svelte';

	let {
		tokenRequired,
		saving,
		error,
		shakeSeq = 0,
		username = $bindable(),
		password = $bindable(),
		confirm = $bindable(),
		token = $bindable(),
		avatar = $bindable(''),
		pickingAvatar = $bindable(false),
		onclearfield,
		onsubmit
	}: {
		tokenRequired: boolean;
		saving: boolean;
		error: SetupFieldError | null;
		shakeSeq?: number;
		username: string;
		password: string;
		confirm: string;
		token: string;
		avatar?: string;
		pickingAvatar?: boolean;
		onclearfield?: (field: SetupErrorField) => void;
		onsubmit: (event: SubmitEvent) => void;
	} = $props();

	let usernameEl = $state<HTMLInputElement | null>(null);
	let passwordEl = $state<HTMLInputElement | null>(null);
	let confirmEl = $state<HTMLInputElement | null>(null);
	let tokenEl = $state<HTMLInputElement | null>(null);
	let formEl = $state<HTMLFormElement | null>(null);
	let avatarTrigger = $state<HTMLButtonElement | null>(null);
	let pickerHeading = $state<HTMLHeadingElement | null>(null);

	const currentFace = $derived(avatarFor(username.trim() || 'admin', avatar || undefined));

	function fieldMessage(field: SetupErrorField): string | null {
		return error?.field === field ? error.message : null;
	}

	async function showAvatarPicker(open: boolean) {
		pickingAvatar = open;
		await tick();
		(open ? pickerHeading : avatarTrigger)?.focus({ preventScroll: true });
	}

	$effect(() => {
		if (!shakeSeq || !error) return;
		if (untrack(() => pickingAvatar)) pickingAvatar = false;
		const target =
			error.field === 'username'
				? usernameEl
				: error.field === 'password'
					? passwordEl
					: error.field === 'confirm'
						? confirmEl
						: error.field === 'token'
							? tokenEl
							: formEl;
		shakeElement(target);
		if (target instanceof HTMLInputElement) {
			target.focus({ preventScroll: true });
		}
	});
	function handleWindowKeydown(event: KeyboardEvent) {
		if (event.key === 'Escape' && pickingAvatar) {
			event.preventDefault();
			void showAvatarPicker(false);
		}
	}
</script>

<svelte:window onkeydown={handleWindowKeydown} />

<div class="-mx-[10px] h-full overflow-clip">
	<div class="welcome-track" style:--step={pickingAvatar ? 1 : 0}>
		<div
			class="flex h-full min-w-0 shrink-0 basis-full flex-col overflow-y-auto px-[10px]"
			inert={pickingAvatar}
		>
			<form
				bind:this={formEl}
				id="setup"
				method="post"
				class="flex flex-col gap-3 text-[13px] font-medium text-text-secondary"
				{onsubmit}
			>
				<div class="mb-1 flex items-center justify-between gap-3">
					<div class="min-w-0">
						<h1 tabindex="-1" class="mb-0!">Create owner account</h1>
						{#if error?.field === 'form'}
							<span role="alert" class="mt-0.5 block truncate text-xs font-medium text-danger">
								{error.message}
							</span>
						{/if}
					</div>
					<button
						bind:this={avatarTrigger}
						type="button"
						disabled={saving}
						title="Choose avatar"
						aria-label={`Choose avatar (${currentFace.label})`}
						class="group relative shrink-0 cursor-pointer rounded-full p-0.5 ring-1 ring-border-primary transition-colors hover:ring-accent focus-visible:ring-2 focus-visible:ring-accent focus-visible:outline-none disabled:pointer-events-none disabled:opacity-60"
						onclick={() => void showAvatarPicker(true)}
					>
						<PersonAvatar name={username.trim() || 'admin'} avatar={currentFace.id} size={40} />
						<span
							class="absolute -right-0.5 -bottom-0.5 grid size-4.5 place-items-center rounded-full bg-surface-elevated text-text-secondary ring-2 ring-surface-secondary transition-colors group-hover:bg-accent-solid group-hover:text-white"
							aria-hidden="true"
						>
							<Pencil size={10} />
						</span>
					</button>
				</div>
				<label class="grid gap-1">
					<span class="flex items-baseline justify-between gap-2">
						<span>Username</span>
						{#if fieldMessage('username')}
							<span role="alert" class="truncate text-xs font-normal text-danger">
								{fieldMessage('username')}
							</span>
						{/if}
					</span>
					<input
						bind:this={usernameEl}
						class="welcome-input"
						id="username"
						name="username"
						autocomplete="username"
						autocapitalize="none"
						spellcheck="false"
						placeholder="admin"
						required
						readonly={saving}
						aria-invalid={error?.field === 'username' ? 'true' : undefined}
						bind:value={username}
						oninput={() => onclearfield?.('username')}
					/>
				</label>
				<label class="grid gap-1">
					<span class="flex items-baseline justify-between gap-2">
						<span>Password</span>
						{#if fieldMessage('password')}
							<span role="alert" class="truncate text-xs font-normal text-danger">
								{fieldMessage('password')}
							</span>
						{/if}
					</span>
					<input
						bind:this={passwordEl}
						class="welcome-input"
						id="password"
						name="password"
						type="password"
						autocomplete="new-password"
						placeholder="At least 8 characters"
						required
						readonly={saving}
						aria-invalid={error?.field === 'password' ? 'true' : undefined}
						bind:value={password}
						oninput={() => onclearfield?.('password')}
					/>
				</label>
				<label class="grid gap-1">
					<span class="flex items-baseline justify-between gap-2">
						<span>Confirm password</span>
						{#if fieldMessage('confirm')}
							<span role="alert" class="truncate text-xs font-normal text-danger">
								{fieldMessage('confirm')}
							</span>
						{/if}
					</span>
					<input
						bind:this={confirmEl}
						class="welcome-input"
						id="confirm"
						name="confirm"
						type="password"
						autocomplete="new-password"
						placeholder="Repeat password"
						required
						readonly={saving}
						aria-invalid={error?.field === 'confirm' ? 'true' : undefined}
						bind:value={confirm}
						oninput={() => onclearfield?.('confirm')}
					/>
				</label>
				{#if tokenRequired}
					<label class="grid gap-1">
						<span class="flex items-baseline justify-between gap-2">
							<span>Setup token</span>
							{#if fieldMessage('token')}
								<span role="alert" class="truncate text-xs font-normal text-danger">
									{fieldMessage('token')}
								</span>
							{/if}
						</span>
						<input
							bind:this={tokenEl}
							class="welcome-input"
							id="token"
							name="setup_token"
							placeholder="setup_token from the server log"
							autocomplete="off"
							data-bwignore="true"
							data-1p-ignore="true"
							data-lpignore="true"
							autocapitalize="none"
							spellcheck="false"
							required
							readonly={saving}
							aria-invalid={error?.field === 'token' ? 'true' : undefined}
							bind:value={token}
							oninput={() => onclearfield?.('token')}
						/>
					</label>
				{/if}
				<!-- Keeps a submit control inside the form so password managers classify signup fields reliably. -->
				<input type="submit" hidden tabindex="-1" />
			</form>
		</div>

		<div
			class="flex h-full min-w-0 shrink-0 basis-full flex-col gap-3 overflow-y-auto px-[10px]"
			inert={!pickingAvatar}
		>
			<header class="flex items-center justify-between gap-2">
				<h1 bind:this={pickerHeading} tabindex="-1" class="mb-0!">Choose avatar</h1>
				<span class="flex items-center gap-2 text-xs font-medium text-text-secondary">
					<PersonAvatar name={currentFace.id} avatar={currentFace.id} size={24} />
					<span>{currentFace.label}</span>
				</span>
			</header>
			<div class="rounded-2xl bg-surface-primary p-2.5">
				<AvatarPickerGrid
					selected={currentFace.id}
					size={42}
					columns="grid-cols-6"
					disabled={saving}
					onselect={(id) => {
						avatar = id;
						void showAvatarPicker(false);
					}}
				/>
			</div>
		</div>
	</div>
</div>
