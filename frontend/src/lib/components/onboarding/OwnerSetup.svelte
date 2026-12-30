<script lang="ts">
	import WelcomeProgress from './WelcomeProgress.svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { ArrowLeft, ArrowRight } from 'lucide-svelte';
	import { ApiRequestError } from '#lib/api/client.js';
	import { createOwner, setupError } from '#lib/api/setup.js';
	import { preloadLogin } from '#lib/auth/loginLoader.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import { welcomeStepsForRole } from '#lib/onboarding/startingPoint.svelte.js';

	const total = welcomeStepsForRole(true).length + 1;
	let started = $state(false);
	let saving = $state(false);
	let error = $state('');
	let username = $state('');
	let password = $state('');
	let confirm = $state('');
	let token = $state('');

	const setupOptions = loadSetup();
	async function loadSetup() {
		const { loginMethods } = await preloadLogin();
		const state = loginMethods.state;
		if (!authStore.isAuthenticated && state.kind === 'ready' && state.methods.kind === 'setup') {
			return { tokenRequired: state.methods.tokenRequired, loginMethods };
		}
		await goto(resolve('login'), { replace: true });
	}

	// Keep the form in place until the layout has loaded the new account.
	$effect(() => {
		if (saving && authStore.isAuthenticated && accountStore.me !== undefined) {
			void goto(resolve('welcome') + '?from=setup', { replace: true });
		}
	});

	async function submit(event: SubmitEvent) {
		event.preventDefault();
		const setup = await setupOptions;
		if (!setup || saving) return;
		const fields = { username: username.trim(), password, confirm, token };
		error = setupError(fields, setup.tokenRequired);
		if (error) return;
		saving = true;
		try {
			await createOwner(fields);
			authStore.adoptActiveSession();
			// Sign-out must use the server's post-setup sign-in methods.
			void setup.loginMethods.load();
		} catch (err) {
			if (err instanceof ApiRequestError && err.code === 'SETUP_COMPLETE') {
				await setup.loginMethods.load();
				await goto(resolve('login'), { replace: true });
				return;
			}
			error = err instanceof Error ? err.message : 'Setup failed';
			saving = false;
		}
	}
</script>

{#await setupOptions then setup}
	{#if setup}
		{#if !started}
			<div class="welcome grid place-items-center py-6! text-center">
				<div>
					<img src="/logo-boxbox-3d.svg" alt="" class="mx-auto w-[148px]" />
					<h1
						class="mt-4 mb-6 text-[clamp(26px,7.6vw,38px)] leading-tight font-semibold tracking-tight"
					>
						Welcome to BoxBox
					</h1>
					<button
						type="button"
						class="welcome-next h-11! rounded-full! px-7!"
						onclick={() => (started = true)}
						{@attach (button) => button.focus({ preventScroll: true })}
					>
						Get started
					</button>
				</div>
			</div>
		{:else}
			<div class="welcome">
				<main class="welcome-card">
					<WelcomeProgress current={1} {total} />
					<section>
						<h1>Create owner account</h1>
						<form
							id="setup"
							method="post"
							class="flex flex-col gap-3 text-[13px] font-medium text-text-secondary"
							onsubmit={submit}
						>
							<label class="grid gap-1">
								Username
								<input
									class="welcome-input"
									id="username"
									name="username"
									autocomplete="username"
									autocapitalize="none"
									spellcheck="false"
									placeholder="admin"
									required
									readonly={saving}
									bind:value={username}
									{@attach (input) => input.focus()}
								/>
							</label>
							<label class="grid gap-1">
								Password
								<input
									class="welcome-input"
									id="password"
									name="password"
									type="password"
									autocomplete="new-password"
									placeholder="At least 8 characters"
									required
									readonly={saving}
									bind:value={password}
								/>
							</label>
							<label class="grid gap-1">
								Confirm password
								<input
									class="welcome-input"
									id="confirm"
									name="confirm"
									type="password"
									autocomplete="new-password"
									placeholder="Repeat password"
									required
									readonly={saving}
									bind:value={confirm}
								/>
							</label>
							{#if setup.tokenRequired}
								<label class="grid gap-1">
									Setup token
									<input
										class="welcome-input"
										id="token"
										name="token"
										placeholder="setup_token from the server log"
										autocomplete="one-time-code"
										autocapitalize="none"
										spellcheck="false"
										required
										readonly={saving}
										bind:value={token}
									/>
								</label>
							{/if}
							{#if error}<p role="alert" class="text-danger">{error}</p>{/if}
						</form>
					</section>
					<footer>
						<button
							type="button"
							class="welcome-back"
							disabled={saving}
							onclick={() => {
								started = false;
								username = password = confirm = token = error = '';
							}}
						>
							<ArrowLeft size={16} /> Back
						</button>
						<button type="submit" form="setup" class="welcome-next" disabled={saving}>
							Continue <ArrowRight size={16} />
						</button>
					</footer>
				</main>
			</div>
		{/if}
	{/if}
{:catch}
	<p role="alert" class="p-6 text-sm text-danger">
		Could not load setup. Reload the page to try again.
	</p>
{/await}
