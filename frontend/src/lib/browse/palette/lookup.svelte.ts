import { onDestroy } from 'svelte';
import { isLocalDesktop } from '#lib/api/desktop.js';
import type { RemoteCatalogSnapshot } from '../catalog.js';
import { accountStore } from '#lib/stores/account.svelte.js';
import { settingsStore } from '#lib/stores/settings.svelte.js';
import { createDelayedFlag } from '#lib/utils/delayedFlag.svelte.js';
import { browseRequests } from '../requests.svelte.js';
import { grants, findFiles, type Grant, type Matches } from './access.js';

type Access =
	| { kind: 'checking' }
	| { kind: 'unavailable'; reason: string }
	| { kind: 'ready'; entries: Grant[] };

const empty: Matches = { items: [], failed: [], more: false };

export function useLookup(
	catalog: () => RemoteCatalogSnapshot | undefined,
	query: () => string,
	close: () => void
) {
	const session = browseRequests.sessionSignal;
	const lifetime = new AbortController();
	const signal = AbortSignal.any([session, lifetime.signal]);
	session.addEventListener('abort', close, { once: true });
	let online = $state(navigator.onLine);
	let attempt = $state(0);
	let access = $state.raw<Access>({ kind: 'checking' });
	let matches = $state.raw<Matches>(empty);
	let searching = $state(false);
	const spinner = createDelayedFlag(() => searching || access.kind === 'checking', 200);

	function reconnect() {
		online = navigator.onLine;
		attempt++;
	}
	window.addEventListener('online', reconnect);
	window.addEventListener('offline', reconnect);
	onDestroy(() => {
		session.removeEventListener('abort', close);
		window.removeEventListener('online', reconnect);
		window.removeEventListener('offline', reconnect);
		lifetime.abort();
	});

	$effect(() => {
		void accountStore.accessRevision;
		void accountStore.storageRevision;
		void attempt;
		if (!online && !isLocalDesktop()) {
			access = { kind: 'unavailable', reason: 'Offline. Reconnect to search your files.' };
			return;
		}
		const request = new AbortController();
		const check = AbortSignal.any([signal, request.signal]);
		access = { kind: 'checking' };
		void grants(catalog(), check).then(
			(entries) => {
				if (!check.aborted) access = { kind: 'ready', entries };
			},
			() => {
				if (!check.aborted)
					access = {
						kind: 'unavailable',
						reason: 'Could not check access. Check your connection.'
					};
			}
		);
		return () => request.abort();
	});

	const entries = $derived(access.kind === 'ready' ? access.entries : []);
	$effect(() => {
		const input = query().trim();
		const scope = entries;
		const hidden = settingsStore.current.showHiddenFiles;
		matches = empty;
		searching = false;
		if (input.length < 2 || !scope.length) return;
		const request = new AbortController();
		const search = AbortSignal.any([signal, request.signal]);
		searching = true;
		const timer = setTimeout(() => {
			void findFiles(scope, input, hidden, search, (batch) => {
				matches = batch;
			}).finally(() => {
				if (!search.aborted) searching = false;
			});
		}, 200);
		return () => {
			clearTimeout(timer);
			request.abort();
		};
	});

	return {
		signal,
		get entries() {
			return entries;
		},
		get matches() {
			return matches;
		},
		get pending() {
			return searching || access.kind === 'checking';
		},
		get loading() {
			return spinner.value;
		},
		get unavailable() {
			return access.kind === 'unavailable' ? access.reason : null;
		},
		get reason() {
			return access.kind === 'checking'
				? 'Checking access…'
				: access.kind === 'unavailable'
					? access.reason
					: null;
		},
		reconnect,
		stop() {
			lifetime.abort();
		}
	};
}
