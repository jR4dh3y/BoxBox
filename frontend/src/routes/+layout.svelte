<script lang="ts">
	import { isLocalDesktop } from '#lib/api/desktop.js';
	import './layout.css';
	import { authStore } from '#lib/stores/auth.svelte.js';
	import { onDestroy, onMount } from 'svelte';
	import { goto } from '$app/navigation';
	import { resolve } from '$app/paths';
	import { page } from '$app/state';
	const dev = import.meta.env.DEV;
	import { browseRequests } from '#lib/browse/requests.svelte.js';
	import Spinner from '#lib/components/ui/Spinner.svelte';
	import { AuthRefreshEvent } from '#lib/api/client.js';
	import { jobsStore } from '#lib/stores/jobs.svelte.js';
	import { websocketStore } from '#lib/stores/websocket.svelte.js';
	import { settingsStore } from '#lib/stores/settings.svelte.js';
	import { accountStore } from '#lib/stores/account.svelte.js';
	import { shareWallpaperStore } from '#lib/stores/shareWallpaper.svelte.js';
	import { resolveBackgroundImage, resolveBackgroundImageUrl } from '#lib/utils/appearance.js';
	import { accentTheme } from '#lib/theme/accent.svelte.js';
	import {
		getWallpaperBackgroundStyle,
		normalizeBackgroundImageMode
	} from '#lib/utils/wallpaper.js';
	import { syncShareWallpaperOnLogin } from '#lib/utils/wallpaperSync.js';

	let { children } = $props();
	let initialized = $state(false);
	let activeSessionRevision = 0;

	// Public routes that don't require authentication. /dev/ holds development-only pages.
	const publicRoutes = dev
		? ['/login', '/setup.html', '/s/', '/invite/', '/dev/']
		: ['/login', '/setup.html', '/s/', '/invite/'];
	const isPublicRoute = $derived(publicRoutes.some((route) => page.url.pathname.startsWith(route)));
	const isLoginPage = $derived(page.url.pathname.startsWith('/login'));
	// Share pages show the share owner's wallpaper, never the visitor's own.
	const isSharePage = $derived(page.url.pathname.startsWith('/s/'));
	let ownBackgroundImage = $state<string | null>(null);
	const ownBackgroundSource = $derived(settingsStore.current.backgroundImage);

	const backgroundImageMode = $derived(
		normalizeBackgroundImageMode(
			isSharePage ? shareWallpaperStore.current?.mode : settingsStore.current.backgroundImageMode
		)
	);

	const backgroundImage = $derived(
		isSharePage ? (shareWallpaperStore.current?.url ?? null) : ownBackgroundImage
	);

	const hasBackgroundImage = $derived(backgroundImage !== null);
	const accentColor = $derived(settingsStore.current.accentColor);
	const accentWallpaper = $derived(
		settingsStore.current.accentColorSource === 'wallpaper' ? backgroundImage : null
	);

	const frostedGlass = $derived(
		hasBackgroundImage &&
			(isSharePage
				? (shareWallpaperStore.current?.frostedGlass ?? false)
				: settingsStore.current.frostedGlass)
	);

	const backgroundImageStyle = $derived(
		backgroundImage ? `url(${JSON.stringify(backgroundImage)})` : undefined
	);
	const backgroundStyle = $derived(getWallpaperBackgroundStyle(backgroundImageMode));

	onMount(() => {
		window.addEventListener(AuthRefreshEvent.eventName, handleAuthRefresh);
		jobsStore.onFinished = () => void browseRequests.changed();
		websocketStore.onStorageChanged = () => {
			accountStore.bumpStorageRevision();
			void browseRequests.changed();
		};
		websocketStore.onAccessChanged = () => {
			accountStore.bumpAccessRevision();
			void browseRequests.changed();
		};
		websocketStore.onSessionRevoked = (reason) => {
			accountStore.teardownClientState();
			authStore.handleSessionRevoked(reason);
			void goto(resolve('login'));
		};
		const disconnectBrowse = browseRequests.connect();
		void authStore.initialize().finally(() => {
			initialized = true;
		});

		return () => {
			window.removeEventListener(AuthRefreshEvent.eventName, handleAuthRefresh);
			disconnectBrowse();
			jobsStore.onFinished = undefined;
			websocketStore.onStorageChanged = undefined;
			websocketStore.onAccessChanged = undefined;
			websocketStore.onSessionRevoked = undefined;
		};
	});

	onDestroy(() => {
		websocketStore.disconnect();
	});

	$effect(() => {
		if (!initialized) return;

		const currentPath = page.url.pathname;

		if (!authStore.isAuthenticated && !isPublicRoute) {
			void import('#lib/auth/loginLoader.js')
				.then(({ preloadLogin }) => preloadLogin())
				.finally(() => {
					if (!authStore.isAuthenticated) void goto(resolve('login'));
				});
		} else if (authStore.isAuthenticated && currentPath.startsWith('/login')) {
			goto(resolve('browse'));
		}
	});

	$effect(() => {
		if (!initialized || isLocalDesktop()) return;

		const rev = authStore.sessionRevision;
		if (authStore.isAuthenticated) {
			websocketStore.connect(authStore.isDevelopment);

			if (rev !== activeSessionRevision) {
				activeSessionRevision = rev;
				jobsStore.loadJobs();
				void accountStore.load();
			}
		} else if (activeSessionRevision !== 0) {
			activeSessionRevision = 0;
			accountStore.teardownClientState();
		}
	});

	$effect(() => {
		if (!initialized || !authStore.isAuthenticated || isLocalDesktop()) return;

		websocketStore.syncJobSubscriptions(jobsStore.active.map((job) => job.id));
	});

	$effect(() => {
		return accentTheme.apply(
			accentColor,
			accentWallpaper,
			!isSharePage && settingsStore.current.wallpaperTint ? backgroundImage : null
		);
	});

	// Show the synchronous result first, then the one that needs a local-image lookup.
	$effect(() => {
		const requested = ownBackgroundSource;
		let cancelled = false;

		ownBackgroundImage = resolveBackgroundImage(requested);
		resolveBackgroundImageUrl(requested)
			.then((url) => {
				if (!cancelled) ownBackgroundImage = url;
			})
			.catch(() => {
				if (!cancelled) ownBackgroundImage = null;
			});

		return () => {
			cancelled = true;
		};
	});

	$effect(() => {
		if (initialized && authStore.isAuthenticated && !isSharePage) syncShareWallpaperOnLogin();
	});

	function handleAuthRefresh(event: Event): void {
		if (!(event instanceof AuthRefreshEvent)) return;

		switch (event.result.kind) {
			case 'succeeded':
				authStore.handleRefreshSuccess();
				return;
			case 'failed':
				authStore.handleRefreshFailure(event.result.error, 'refresh');
				return;
			default: {
				const exhaustive: never = event.result;
				return exhaustive;
			}
		}
	}
</script>

<div
	class="app-shell"
	style:--wallpaper-image={backgroundImageStyle}
	style:--wallpaper-tint={accentTheme.wallpaperColor ?? undefined}
	data-wallpaper-tint={!isSharePage &&
	hasBackgroundImage &&
	settingsStore.current.wallpaperTint &&
	accentTheme.wallpaperColor
		? 'true'
		: undefined}
	data-has-background={hasBackgroundImage ? 'true' : undefined}
	data-background-mode={hasBackgroundImage ? backgroundImageMode : undefined}
	data-frosted-glass={frostedGlass ? 'true' : undefined}
>
	{#if hasBackgroundImage}
		<div
			class="app-personal-background"
			style:background-image="var(--wallpaper-image)"
			style:background-size={backgroundStyle.size}
			style:background-repeat={backgroundStyle.repeat}
			style:background-position={backgroundStyle.position}
			aria-hidden="true"
		></div>
	{/if}

	<div class="app-content">
		{#if !initialized || (!authStore.isAuthenticated && !isPublicRoute)}
			<div class="flex min-h-screen items-center justify-center bg-surface-primary">
				<Spinner size="lg" />
			</div>
		{:else if isLoginPage}
			<main>{@render children()}</main>
		{:else}
			{@render children()}
		{/if}
		{#if authStore.authAlert}
			{#await import('#lib/components/AuthAlertBanner.svelte') then { default: AuthAlertBanner }}
				<AuthAlertBanner {isLoginPage} />
			{/await}
		{/if}
	</div>
</div>
