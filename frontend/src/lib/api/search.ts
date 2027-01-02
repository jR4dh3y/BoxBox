/**
 * Search by name, by the words inside files and by meaning. GET /api/v1/search
 * Typing loads this module, so the first download leaves it out.
 */
import { api } from './client';
import {
	oneOf,
	optionalWhole,
	parseSearchCatalogItem,
	strings,
	whole,
	type CatalogItem
} from './catalogItem';
import { array, boolean, record, string } from './parse';
import { parseRemotePath, qualifyPath, sourceEndpoint } from './remotePaths';

/** Where matched words came from; `media` is the photo, frame or sound itself. */
export const MATCH_SOURCES = ['text', 'pdf', 'tags', 'ocr', 'speech', 'media'] as const;
export type MatchSource = (typeof MATCH_SOURCES)[number];

export interface SnippetPart {
	text: string;
	/** A searched word. */
	match: boolean;
}

/** Where in a file the match is: a PDF page or slide from 1, or a moment in a recording. */
export interface MatchSpot {
	source: MatchSource;
	page?: number;
	atMs?: number;
	snippet: SnippetPart[];
}

export type SearchMatch =
	{ kind: 'name' } | ({ kind: 'text' } & MatchSpot) | ({ kind: 'meaning' } & MatchSpot);

export interface SearchResult extends CatalogItem {
	/** Absent for a server that does not say why a file matched. */
	match?: SearchMatch;
}

/** `catalog`: the whole folder is indexed; `partial`: part of it; `names`: none, names only. */
export type SearchCoverage = 'catalog' | 'partial' | 'names';
/** `off`: no processor or paused; `unavailable`: it did not answer; `limit`: monthly limit reached. */
export type MeaningState = 'on' | 'off' | 'unavailable' | 'limit';

export interface SearchResponse {
	path: string;
	query: string;
	results: SearchResult[];
	count: number;
	coverage: SearchCoverage;
	/** Indexed folders inside the search still being scanned. */
	indexing: string[];
	meaning: MeaningState;
}

function parseSnippet(value: unknown): SnippetPart[] {
	if (value === undefined || value === null) return [];
	return array(value, 'snippet').map((part) => {
		const fields = record(part, 'snippet part');
		return {
			text: string(fields.text, 'snippet text'),
			match: fields.match === undefined ? false : boolean(fields.match, 'snippet match')
		};
	});
}

export function parseSearchMatch(value: unknown): SearchMatch | undefined {
	if (value === undefined || value === null) return undefined;
	const match = record(value, 'match');
	const kind = oneOf(['name', 'text', 'meaning'] as const, match.kind, 'match kind');
	if (kind === 'name') return { kind };
	const spot: MatchSpot = {
		source: oneOf(MATCH_SOURCES, match.source, 'match source'),
		snippet: parseSnippet(match.snippet)
	};
	const page = optionalWhole(match.page, 'match page');
	const atMs = optionalWhole(match.atMs, 'match moment');
	if (page) spot.page = page;
	if (atMs !== undefined) spot.atMs = atMs;
	return { kind, ...spot };
}

export async function search(
	path: string,
	query: string,
	signal?: AbortSignal
): Promise<SearchResponse> {
	const source = parseRemotePath(path);
	const response = record(
		await api.get<unknown>(
			sourceEndpoint(source, '/search'),
			{ path: source.path, q: query },
			signal
		),
		'search response'
	);
	return {
		path: qualifyPath(source, string(response.path, 'search path')),
		query: string(response.query, 'query'),
		results: array(response.results, 'search results').map((value) => {
			const result: SearchResult = parseSearchCatalogItem(value, source);
			const match = parseSearchMatch(record(value, 'search result').match);
			if (match) result.match = match;
			return result;
		}),
		count: whole(response.count, 'count'),
		coverage:
			response.coverage === undefined || response.coverage === null
				? 'names'
				: oneOf(['catalog', 'partial', 'names'] as const, response.coverage, 'coverage'),
		indexing:
			response.indexing === undefined || response.indexing === null
				? []
				: strings(response.indexing, 'indexing folders'),
		meaning:
			response.meaning === undefined || response.meaning === null
				? 'off'
				: oneOf(['on', 'off', 'unavailable', 'limit'] as const, response.meaning, 'meaning')
	};
}
