/** Who processes data, where it goes and what it cost, for owners. */
import { api } from './client';
import { oneOf, optionalWhole, strings, whole } from './catalogItem';
import { parseKinds, type DataKind } from './catalog';
import { array, boolean, optionalString, record, string } from './parse';

/** `off`, the default, sends nothing; `openai` is any OpenAI-compatible server. */
export const PROVIDERS = ['off', 'ollama', 'openai', 'gemini'] as const;
export type Provider = (typeof PROVIDERS)[number];

export type DestinationKind = 'this-server' | 'local-network' | 'internet';

export type ProcessingState =
	| { kind: 'off' | 'paused' | 'limit' | 'key-missing' }
	| { kind: 'idle' | 'working'; waiting: number }
	| { kind: 'unreachable'; reason: string };

/** Per calendar month; 0 means no limit. */
export interface ProcessingLimit {
	requests: number;
	tokens: number;
}

export interface ProcessingStatus {
	provider: Provider;
	endpoint: string;
	embedModel: string;
	readModel: string;
	/** An API key is in the server's configuration. */
	keySet: boolean;
	/** Set when config.yaml or the environment fixes the choice; Settings cannot change it. */
	managedBy?: 'yaml' | 'env';
	destination?: { kind: DestinationKind; host: string };
	paused: boolean;
	limit: ProcessingLimit;
	usage: { month: string; requests: number; tokens: number; bytesSent: number };
	state: ProcessingState;
	sends: { folderId: number; path: string; kinds: DataKind[] }[];
	/** Whether the search model takes pictures and sound, beside text. */
	inputs: { image: boolean; audio: boolean };
}

export interface ProcessingChoice {
	provider: Provider;
	/** Empty takes the provider's default. */
	endpoint: string;
	embedModel: string;
	readModel: string;
	limit: ProcessingLimit;
}

export interface ProcessingCheck {
	embedFound: boolean;
	readFound: boolean;
	/** The models the processor offers. */
	models: string[];
}

function parseState(value: unknown): ProcessingState {
	const state = record(value, 'processing state');
	const kind = oneOf(
		['off', 'idle', 'working', 'paused', 'limit', 'unreachable', 'key-missing'] as const,
		state.kind,
		'processing state'
	);
	switch (kind) {
		case 'idle':
		case 'working':
			return { kind, waiting: optionalWhole(state.waiting, 'waiting count') ?? 0 };
		case 'unreachable':
			return { kind, reason: optionalString(state.reason, 'reason') ?? '' };
		default:
			return { kind };
	}
}

function parseLimit(value: unknown): ProcessingLimit {
	const limit = record(value, 'monthly limit');
	return {
		requests: whole(limit.requests, 'request limit'),
		tokens: whole(limit.tokens, 'token limit')
	};
}

export function parseProcessingStatus(value: unknown): ProcessingStatus {
	const body = record(value, 'processing');
	const usage = record(body.usage, 'usage');
	const inputs = record(body.inputs, 'inputs');
	const managed = optionalString(body.managedBy, 'managed by');
	const destination =
		body.destination === undefined || body.destination === null
			? undefined
			: record(body.destination, 'destination');
	return {
		provider: oneOf(PROVIDERS, body.provider, 'provider'),
		endpoint: optionalString(body.endpoint, 'endpoint') ?? '',
		embedModel: optionalString(body.embedModel, 'search model') ?? '',
		readModel: optionalString(body.readModel, 'reading model') ?? '',
		keySet: boolean(body.keySet, 'key flag'),
		...(managed ? { managedBy: oneOf(['yaml', 'env'] as const, managed, 'managed by') } : {}),
		...(destination
			? {
					destination: {
						kind: oneOf(
							['this-server', 'local-network', 'internet'] as const,
							destination.kind,
							'destination'
						),
						host: string(destination.host, 'destination host')
					}
				}
			: {}),
		paused: boolean(body.paused, 'paused flag'),
		limit: parseLimit(body.limit),
		usage: {
			month: string(usage.month, 'usage month'),
			requests: whole(usage.requests, 'requests used'),
			tokens: whole(usage.tokens, 'tokens used'),
			bytesSent: whole(usage.bytesSent, 'bytes sent')
		},
		state: parseState(body.state),
		sends: array(body.sends, 'sends').map((entry) => {
			const send = record(entry, 'send');
			return {
				folderId: whole(send.folderId, 'folder id'),
				path: string(send.path, 'folder path'),
				kinds: parseKinds(send.kinds)
			};
		}),
		inputs: {
			image: boolean(inputs.image, 'image input'),
			audio: boolean(inputs.audio, 'audio input')
		}
	};
}

export async function getProcessing(signal?: AbortSignal): Promise<ProcessingStatus> {
	return parseProcessingStatus(await api.get<unknown>('/processing', undefined, signal));
}

/** Saves the choice and answers with the new status; 409 CONFIG_LOCKED when it is managed. */
export async function setProcessing(choice: ProcessingChoice): Promise<ProcessingStatus> {
	return parseProcessingStatus(await api.put<unknown>('/processing', choice));
}

/** Checks the models without saving. */
export async function testProcessing(choice: ProcessingChoice): Promise<ProcessingCheck> {
	const body = record(await api.post<unknown>('/processing/test', choice), 'processing check');
	return {
		embedFound: boolean(body.embedFound, 'search model found'),
		readFound: boolean(body.readFound, 'reading model found'),
		models: body.models === undefined ? [] : strings(body.models, 'models')
	};
}

export async function pauseProcessing(paused: boolean): Promise<void> {
	await api.post<unknown>('/processing/pause', { paused });
}
