import {
	createInvite,
	listPeople,
	type CreatedInvite,
	type NASMapping,
	type PeopleOverviewResponse,
	type UserRole
} from '#lib/api/people.js';

type Directory =
	| { kind: 'loading' }
	| { kind: 'error'; message: string }
	| { kind: 'ready'; overview: PeopleOverviewResponse };

// The server returns a link only once. Keep links in memory for the life of this wizard.
export class WelcomeInvites {
	directory = $state<Directory>({ kind: 'loading' });
	created = $state<CreatedInvite[]>([]);
	busy = $state(false);
	error = $state('');
	name = $state('');
	role = $state<UserRole>('member');

	async load(signal?: AbortSignal) {
		if (this.directory.kind !== 'ready') {
			this.directory = { kind: 'loading' };
		}
		try {
			const overview = await listPeople(signal);
			if (!signal?.aborted) this.directory = { kind: 'ready', overview };
		} catch (err) {
			if (!signal?.aborted && this.directory.kind !== 'ready')
				this.directory = {
					kind: 'error',
					message: err instanceof Error ? err.message : 'Unable to load people.'
				};
		}
	}

	pending(username: string) {
		if (this.directory.kind !== 'ready') return;
		return this.directory.overview.invites.find(
			(invite) => invite.username === username && invite.status === 'pending'
		);
	}
	hasCreated(username: string): boolean {
		return this.created.some(({ invite }) => invite.username === username);
	}

	async invite(mapping?: NASMapping) {
		if (this.busy) return;
		const username = mapping?.username ?? this.name.trim();
		const previous = mapping && this.pending(username);
		if (!username) return;
		this.busy = true;
		this.error = '';
		try {
			const link = await createInvite({
				username,
				displayName: previous?.displayName ?? username,
				role: previous?.role ?? mapping?.role ?? this.role,
				grants:
					previous?.grants?.map(({ path, level, capabilities }) => ({
						path,
						level,
						capabilities
					})) ?? [],
				expiresInHours: 72
			});
			// The API replaces a pending link for the same recipient.
			this.created = [...this.created.filter(({ invite }) => invite.username !== username), link];
			if (!mapping) {
				this.name = '';
				this.role = 'member';
			}
		} catch (err) {
			this.error = err instanceof Error ? err.message : 'Unable to create invitation.';
		} finally {
			this.busy = false;
		}
	}
}
