<script lang="ts">
	import { onDestroy, onMount, tick, untrack } from 'svelte';
	import { goto, preloadCode } from '$app/navigation';
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	import { ArrowLeft, ArrowRight, Folder } from 'lucide-svelte';
	import { ApiRequestError } from '#lib/api/client.js';
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import { listMyAccess, type EffectiveAccessEntry } from '#lib/api/people.js';
	import {
		createOwner,
		setupFieldError,
		type SetupErrorField,
		type SetupFieldError
	} from '#lib/api/setup.js';
	import { preloadLogin } from '#lib/auth/loginLoader.js';
	import { WelcomeInvites } from '#lib/onboarding/invites.svelte.js';
	import {
		startingPoint,
		welcomeStepsForRole,
		type WelcomeEntry,
		type WelcomeStep
	} from '#lib/onboarding/startingPoint.svelte.js';
	import { WelcomeStorage } from '#lib/onboarding/storage.svelte.js';
	import { profileArtStore } from '#lib/settings/profileArt.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import Button from '#lib/components/ui/Button.svelte';
	import AnimatedLogo from '#lib/components/AnimatedLogo.svelte';
	import OwnerSetup from './OwnerSetup.svelte';
	import ProfileCover from './ProfileCover.svelte';
	import WelcomeDesktopStep from './WelcomeDesktopStep.svelte';
	import WelcomePeopleStep from './WelcomePeopleStep.svelte';
	import WelcomeProgress from './WelcomeProgress.svelte';
	import WelcomeStorageStep from './WelcomeStorageStep.svelte';

	type WizardSlide = 'owner' | WelcomeStep;
	type SetupConfig = {
		tokenRequired: boolean;
		loginMethods: Awaited<ReturnType<typeof preloadLogin>>['loginMethods'];
	};

	const startedOnSetupRoute = page.url.pathname === '/setup.html';

	let setupState = $state<
		| { kind: 'none' }
		| { kind: 'loading' }
		| { kind: 'ready'; config: SetupConfig }
		| { kind: 'error' }
	>(startedOnSetupRoute ? { kind: 'loading' } : { kind: 'none' });
	let view = $state<'intro' | 'wizard'>(startedOnSetupRoute ? 'intro' : 'wizard');

	let saving = $state(false);
	let setupFormError = $state<SetupFieldError | null>(null);
	let setupShakeSeq = $state(0);
	let username = $state('');
	let password = $state('');
	let confirm = $state('');
	let token = $state('');
	let avatar = $state('');
	let pickingAvatar = $state(false);

	let activeIndex = $state(0);
	let retrying = $state(false);
	let leaving = $state(false);

	let storage = $state(new WelcomeStorage());
	let invitations = $state(new WelcomeInvites());
	let accessEntries = $state<EffectiveAccessEntry[] | null>(null);
	let accessError = $state(false);
	let loadedSessionRevision = -1;

	let introButton = $state<HTMLButtonElement | null>(null);
	let trackEl = $state<HTMLElement | null>(null);
	let cardEl = $state<HTMLElement | null>(null);
	let cardBodyEl = $state<HTMLElement | null>(null);
	let tintEl = $state<HTMLElement | null>(null);
	let morphing = $state(false);
	let activeMorphs: Animation[] = [];

	function cancelMorphs() {
		for (const anim of activeMorphs) anim.cancel();
		activeMorphs = [];
	}

	onDestroy(cancelMorphs);

	function buttonClipInset(): string | null {
		if (!introButton || !cardEl) return null;
		const b = introButton.getBoundingClientRect();
		const c = cardEl.getBoundingClientRect();
		if (!b.width || !c.width) return null;
		const top = Math.max(0, b.top - c.top);
		const right = Math.max(0, c.right - b.right);
		const bottom = Math.max(0, c.bottom - b.bottom);
		const left = Math.max(0, b.left - c.left);
		const radius = Math.round(b.height / 2);
		return `inset(${top.toFixed(1)}px ${right.toFixed(1)}px ${bottom.toFixed(1)}px ${left.toFixed(1)}px round ${radius}px)`;
	}

	function openFromIntro() {
		if (view !== 'intro' || morphing) return;
		cancelMorphs();
		const startClip = prefersReducedMotion() ? null : buttonClipInset();
		view = 'wizard';
		if (!startClip || !cardEl || !cardBodyEl || !tintEl) return;
		morphing = true;
		const expand = cardEl.animate(
			[
				{
					clipPath: startClip,
					borderColor: 'color-mix(in srgb, var(--color-accent) 60%, transparent)',
					boxShadow: '0 8px 28px rgb(38 104 236 / 30%)'
				},
				{
					clipPath: 'inset(0px 0px 0px 0px round 22px)',
					borderColor: 'var(--color-border-primary)',
					boxShadow: 'inset 0 1px rgb(255 255 255 / 5%), 0 20px 60px rgb(0 0 0 / 12%)'
				}
			],
			{ duration: 420, easing: 'cubic-bezier(0.16, 1, 0.3, 1)' }
		);
		const tintFade = tintEl.animate([{ opacity: 0.55 }, { opacity: 0 }], {
			duration: 220,
			easing: 'cubic-bezier(0.16, 1, 0.3, 1)'
		});
		const bodyIn = cardBodyEl.animate(
			[
				{ opacity: 0, transform: 'scale(0.92) translate3d(0, 8px, 0)' },
				{ opacity: 1, transform: 'scale(1) translate3d(0, 0, 0)' }
			],
			{
				delay: 40,
				duration: 340,
				fill: 'backwards',
				easing: 'cubic-bezier(0.16, 1, 0.3, 1)'
			}
		);
		activeMorphs = [expand, tintFade, bodyIn];
		expand.onfinish = () => {
			morphing = false;
			activeMorphs = [];
			// Focus after the morph settles so browser/extension autofill overlays anchor to final rects.
			trackEl?.querySelector<HTMLInputElement>('#username')?.focus({ preventScroll: true });
		};
	}

	const effectiveUrl = $derived(page.shallow?.url ?? page.url);
	const fromParam = $derived(effectiveUrl.searchParams.get('from'));
	const entry = $derived<WelcomeEntry>(
		startedOnSetupRoute || fromParam === 'setup'
			? 'setup'
			: fromParam === 'invite'
				? 'invite'
				: 'automatic'
	);

	const me = $derived(accountStore.me);
	const owner = $derived(startedOnSetupRoute || me?.role === 'owner');
	const art = $derived(entry === 'automatic' ? profileArtStore.art : undefined);
	const loadingArt = $derived(entry === 'automatic' && profileArtStore.isLoading);

	const slides = $derived<WizardSlide[]>(
		startedOnSetupRoute ? ['owner', ...welcomeStepsForRole(true)] : welcomeStepsForRole(owner)
	);
	const activeSlide = $derived<WizardSlide>(slides[activeIndex] ?? slides[0]);
	const offset = $derived(!startedOnSetupRoute && owner && entry === 'setup' ? 1 : 0);
	const total = $derived(slides.length + offset);
	const canGoBackToPrevStep = $derived(startedOnSetupRoute ? activeIndex > 1 : activeIndex > 0);

	const bypass = $derived(
		!startedOnSetupRoute &&
			(isLocalDesktop() ||
				authStore.isDevelopment ||
				(me && !startingPoint.shouldShow(me.username, entry)))
	);

	onMount(() => {
		if (!startedOnSetupRoute) return;
		let cancelled = false;
		void preloadLogin()
			.then(({ loginMethods }) => {
				if (cancelled) return;
				const state = loginMethods.state;
				if (
					!authStore.isAuthenticated &&
					state.kind === 'ready' &&
					state.methods.kind === 'setup'
				) {
					setupState = {
						kind: 'ready',
						config: { tokenRequired: state.methods.tokenRequired, loginMethods }
					};
					return;
				}
				void goto(resolve('login'), { replace: true });
			})
			.catch(() => {
				if (!cancelled) setupState = { kind: 'error' };
			});
		return () => {
			cancelled = true;
		};
	});

	// Redirect away when welcome is bypassed outside first-run setup.
	$effect(() => {
		if (bypass && !leaving) void goto(resolve('browse'), { replace: true });
	});

	// Load authenticated step data once the account is ready (and reset if session changes).
	$effect(() => {
		const account = me;
		const sessionRev = authStore.sessionRevision;
		if (!account || bypass) return;

		if (loadedSessionRevision !== sessionRev) {
			loadedSessionRevision = sessionRev;
			storage = new WelcomeStorage();
			invitations = new WelcomeInvites();
			accessEntries = null;
			accessError = false;
		}

		const controller = new AbortController();
		if (entry === 'automatic') {
			void profileArtStore.load();
		}
		if (account.role === 'owner') {
			void untrack(() => invitations.load(controller.signal));
		} else {
			void listMyAccess()
				.then((result) => {
					if (!controller.signal.aborted) {
						accessEntries = result.entries;
						accessError = false;
					}
				})
				.catch(() => {
					if (!controller.signal.aborted) accessError = true;
				});
		}
		return () => controller.abort();
	});

	$effect(() => {
		if (!me || untrack(() => bypass)) return;
		// Overview is lazy even after SvelteKit loads the browser route.
		void Promise.allSettled([preloadCode('/browse'), import('#lib/components/Overview.svelte')]);
		const release = untrack(() => browseRequests.observeCatalog('drives'));
		// Let the browser take over any in-flight requests before releasing the last reader.
		return () => {
			void tick().then(release);
		};
	});

	// Keep detected drives synchronized with storage revisions for owners.
	$effect(() => {
		const account = me;
		if (!account || account.role !== 'owner' || bypass) return;
		void accountStore.storageRevision;
		const controller = new AbortController();
		void untrack(() => storage.refresh(false, controller.signal));
		return () => controller.abort();
	});

	// After owner setup finishes and the session account loads, slide directly to Server storage.
	$effect(() => {
		if (!saving || !authStore.isAuthenticated || accountStore.me === undefined) return;
		saving = false;
		activeIndex = 1;
		void goto(resolve('welcome') + '?from=setup', { shallow: true, replace: true });
	});

	// Move focus gently to the active stage/slide without scrolling the viewport.
	$effect(() => {
		const currentView = view;
		const idx = activeIndex;
		const ready = startedOnSetupRoute ? setupState.kind === 'ready' : Boolean(me);
		if (!ready) return;
		let cancelled = false;
		void tick().then(() => {
			if (cancelled) return;
			if (currentView === 'intro') {
				introButton?.focus({ preventScroll: true });
				return;
			}
			const slideEl = trackEl?.children.item(idx);
			if (!(slideEl instanceof HTMLElement)) return;
			if (slides[idx] === 'owner') {
				if (!untrack(() => morphing)) {
					slideEl.querySelector<HTMLInputElement>('#username')?.focus({ preventScroll: true });
				}
			} else {
				slideEl.querySelector<HTMLElement>('h1:not([inert] *)')?.focus({ preventScroll: true });
			}
		});
		return () => {
			cancelled = true;
		};
	});

	function prefersReducedMotion(): boolean {
		return (
			typeof window !== 'undefined' && window.matchMedia('(prefers-reduced-motion: reduce)').matches
		);
	}

	function clearSetupFieldError(field: SetupErrorField) {
		if (setupFormError && (setupFormError.field === field || setupFormError.field === 'form')) {
			setupFormError = null;
		}
	}

	async function submitOwnerSetup(event: SubmitEvent) {
		event.preventDefault();
		if (setupState.kind !== 'ready' || saving) return;
		const { tokenRequired, loginMethods } = setupState.config;
		const fields = {
			username: username.trim(),
			password,
			confirm,
			token,
			...(avatar ? { avatar } : {})
		};
		const validation = setupFieldError(fields, tokenRequired);
		if (validation) {
			setupFormError = validation;
			if (validation.field === 'confirm') confirm = '';
			if (validation.field === 'token') token = '';
			setupShakeSeq += 1;
			return;
		}
		setupFormError = null;
		saving = true;
		try {
			await createOwner(fields);
			password = '';
			confirm = '';
			token = '';
			avatar = '';
			pickingAvatar = false;
			authStore.adoptActiveSession();
			// Sign-out must use the server's post-setup sign-in methods.
			void loginMethods.load();
		} catch (err) {
			if (err instanceof ApiRequestError && err.code === 'SETUP_COMPLETE') {
				await loginMethods.load();
				await goto(resolve('login'), { replace: true });
				return;
			}
			const message = err instanceof Error ? err.message : 'Setup failed';
			const isTokenError =
				(err instanceof ApiRequestError && err.code === 'SETUP_TOKEN') ||
				/setup token/i.test(message);
			if (isTokenError) {
				token = '';
				setupFormError = { field: 'token', message: 'Setup token is invalid' };
			} else if (/password/i.test(message)) {
				setupFormError = { field: 'password', message };
			} else if (/username/i.test(message)) {
				setupFormError = { field: 'username', message };
			} else {
				setupFormError = { field: 'form', message };
			}
			setupShakeSeq += 1;
			saving = false;
		}
	}

	function returnToIntro() {
		if (saving || morphing) return;
		cancelMorphs();
		const resetFields = () => {
			username = '';
			password = '';
			confirm = '';
			token = '';
			avatar = '';
			pickingAvatar = false;
			setupFormError = null;
		};
		const endClip = prefersReducedMotion() ? null : buttonClipInset();
		if (!endClip || !cardEl || !cardBodyEl || !tintEl) {
			resetFields();
			view = 'intro';
			return;
		}
		morphing = true;
		const bodyOut = cardBodyEl.animate(
			[
				{ opacity: 1, transform: 'scale(1) translate3d(0, 0, 0)' },
				{ opacity: 0, transform: 'scale(0.93) translate3d(0, 6px, 0)' }
			],
			{ duration: 150, easing: 'cubic-bezier(0.4, 0, 1, 1)', fill: 'forwards' }
		);
		const tintIn = tintEl.animate([{ opacity: 0 }, { opacity: 0.72 }], {
			duration: 200,
			delay: 50,
			easing: 'ease-out',
			fill: 'forwards'
		});
		const collapse = cardEl.animate(
			[
				{
					clipPath: 'inset(0px 0px 0px 0px round 22px)',
					borderColor: 'var(--color-border-primary)'
				},
				{
					clipPath: endClip,
					borderColor: 'color-mix(in srgb, var(--color-accent) 60%, transparent)'
				}
			],
			{ duration: 320, easing: 'cubic-bezier(0.32, 0, 0.2, 1)', fill: 'forwards' }
		);
		activeMorphs = [bodyOut, tintIn, collapse];
		collapse.onfinish = () => {
			resetFields();
			view = 'intro';
			morphing = false;
			cancelMorphs();
		};
	}

	async function retryAccount() {
		retrying = true;
		await accountStore.load();
		retrying = false;
	}

	async function openBrowse() {
		if (leaving || !me) return;
		leaving = true;
		startingPoint.dismiss(me.username);
		const navigate = () => goto(resolve('browse'), { replace: true });
		if (prefersReducedMotion() || !cardEl || !document.startViewTransition) {
			await navigate();
			return;
		}

		const { top, right, bottom, left } = cardEl.getBoundingClientRect();
		const root = document.documentElement;
		root.style.setProperty(
			'--welcome-clip',
			`inset(${top}px ${innerWidth - right}px ${innerHeight - bottom}px ${left}px round 22px)`
		);
		root.classList.add('welcome-unfold');
		try {
			await document.startViewTransition(navigate).finished;
		} finally {
			root.classList.remove('welcome-unfold');
			root.style.removeProperty('--welcome-clip');
		}
	}
</script>

{#snippet wizardCard()}
	<main class="welcome-card welcome-wizard-card" bind:this={cardEl}>
		<div class="welcome-morph-tint" bind:this={tintEl} aria-hidden="true"></div>
		<div class="welcome-card-body" bind:this={cardBodyEl}>
			<WelcomeProgress current={activeIndex + offset + 1} {total} />
			<div class="welcome-viewport">
				<div class="welcome-track" style:--step={activeIndex} bind:this={trackEl}>
					{#each slides as slide, slideIndex (slide)}
						<section class="welcome-slide" inert={slideIndex !== activeIndex}>
							{#if slide === 'owner' && setupState.kind === 'ready' && view === 'wizard'}
								<OwnerSetup
									tokenRequired={setupState.config.tokenRequired}
									{saving}
									error={setupFormError}
									shakeSeq={setupShakeSeq}
									bind:username
									bind:password
									bind:confirm
									bind:token
									bind:avatar
									bind:pickingAvatar
									onclearfield={clearSetupFieldError}
									onsubmit={submitOwnerSetup}
								/>
							{:else if me}
								{#if slide === 'welcome'}
									<div class="flex flex-col items-center gap-1 text-center">
										<div class="w-full">
											<ProfileCover
												centered
												{art}
												loading={loadingArt}
												name={me.username}
												avatar={me.avatar}
											/>
										</div>
										<h1 tabindex="-1" class="welcome-title">
											Welcome, {me.displayName || me.username}
										</h1>
									</div>
									{#if accessError}
										<p role="alert" class="text-sm text-danger">Couldn’t load your folders.</p>
									{:else if accessEntries?.length}
										<ul
											class="m-0 max-h-64 list-none divide-y divide-border-secondary overflow-auto p-0"
										>
											{#each accessEntries as item (`${item.source}:${item.path}`)}
												<li class="flex items-center gap-2 py-3 text-[13px]">
													<Folder size={16} class="shrink-0 text-text-secondary" />
													<span class="flex-1 truncate">{item.path}</span>
													<span class="text-xs text-text-muted">
														{item.level === 'edit' ? 'Can edit' : 'View only'}
													</span>
												</li>
											{/each}
										</ul>
									{/if}
								{:else if slide === 'storage'}
									<WelcomeStorageStep {storage} />
								{:else if slide === 'people'}
									<WelcomePeopleStep {invitations} username={me.username} photo={art?.photo} />
								{:else if slide === 'desktop'}
									<WelcomeDesktopStep />
								{/if}
							{:else if me === null && slide !== 'owner'}
								<div class="flex items-center justify-between gap-3 py-4" role="alert">
									<span>Couldn’t load your account.</span>
									<Button disabled={retrying} onclick={retryAccount}>Retry</Button>
								</div>
							{/if}
						</section>
					{/each}
				</div>
			</div>

			<footer>
				{#if activeSlide === 'owner'}
					{#if pickingAvatar}
						<button type="button" class="welcome-back" onclick={() => (pickingAvatar = false)}>
							<ArrowLeft size={16} /> Back
						</button>
						<button type="button" class="welcome-next" onclick={() => (pickingAvatar = false)}>
							Done
						</button>
					{:else}
						<button
							type="button"
							class="welcome-back"
							disabled={saving || morphing}
							onclick={returnToIntro}
						>
							<ArrowLeft size={16} /> Back
						</button>
						<button type="submit" form="setup" class="welcome-next" disabled={saving || morphing}>
							Continue <ArrowRight size={16} />
						</button>
					{/if}
				{:else}
					{#if canGoBackToPrevStep}
						<button
							type="button"
							class="welcome-back"
							disabled={invitations.busy}
							onclick={() => activeIndex--}
						>
							<ArrowLeft size={16} /> Back
						</button>
					{:else}
						<button type="button" class="welcome-back" onclick={openBrowse}> Skip setup </button>
					{/if}
					{#if activeSlide === 'desktop'}
						<button type="button" class="welcome-next" onclick={openBrowse}>
							Continue in browser
						</button>
					{:else}
						<button
							type="button"
							class="welcome-next"
							disabled={invitations.busy}
							onclick={() => activeIndex++}
						>
							{activeSlide === 'people' && !invitations.created.length ? 'Skip' : 'Next'}
							<ArrowRight size={16} />
						</button>
					{/if}
				{/if}
			</footer>
		</div>
	</main>
{/snippet}

{#if startedOnSetupRoute}
	{#if setupState.kind === 'error'}
		<p role="alert" class="p-6 text-sm text-danger">
			Could not load setup. Reload the page to try again.
		</p>
	{:else if setupState.kind === 'ready'}
		<div class="welcome welcome-stage">
			<div
				class="welcome-layer welcome-intro"
				hidden={activeIndex > 0}
				data-active={view === 'intro' ? 'true' : 'false'}
				inert={view !== 'intro'}
			>
				<div>
					<div class="welcome-intro-hero">
						<div class="mx-auto aspect-[57/41] w-[148px]">
							<AnimatedLogo />
						</div>
						<h1
							class="mt-4 mb-6 text-[clamp(26px,7.6vw,38px)] leading-tight font-semibold tracking-tight"
						>
							Welcome to BoxBox
						</h1>
					</div>
					<button
						bind:this={introButton}
						type="button"
						class="welcome-next welcome-start-btn h-11! rounded-full! px-7!"
						disabled={morphing}
						onclick={openFromIntro}
					>
						Get started
					</button>
				</div>
			</div>

			<div
				class="welcome-layer welcome-card-layer"
				data-active={view === 'wizard' ? 'true' : 'false'}
				inert={view !== 'wizard'}
			>
				{@render wizardCard()}
			</div>
		</div>
	{/if}
{:else if !bypass || leaving}
	<div class="welcome welcome-stage">
		{#if me}
			{@render wizardCard()}
		{:else if me === null}
			<div class="welcome-card flex items-center justify-between gap-3" role="alert">
				Couldn’t load your account.
				<Button disabled={retrying} onclick={retryAccount}>Retry</Button>
			</div>
		{/if}
	</div>
{/if}
