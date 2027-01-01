import { readFile } from 'node:fs/promises';
import adapter from '@sveltejs/adapter-static';
import { vitePreprocess } from '@sveltejs/vite-plugin-svelte';
import tailwindcss from '@tailwindcss/vite';
import { sveltekit } from '@sveltejs/kit/vite';
import { defineConfig, type Plugin } from 'vite';
import { lucideSprite } from './scripts/lucide-sprite.ts';

const minifyClient: Plugin = {
	name: 'boxbox-minify-client',
	apply: 'build',
	applyToEnvironment: (environment) => environment.name === 'client',
	enforce: 'post',
	// The async shell script is copied as a static asset, outside the chunk pipeline.
	async generateBundle() {
		const { minify } = await import('@swc/core');
		const source = await readFile(new URL('./static/early-fetch.js', import.meta.url), 'utf8');
		const { code } = await minify(source, { module: false });
		this.emitFile({ type: 'asset', fileName: 'early-fetch.js', source: code });
	},
	async renderChunk(code, _chunk, output) {
		const { minify } = await import('@swc/core');
		const result = await minify(code, {
			module: true,
			compress: { passes: 3 },
			format: { comments: 'some' },
			sourceMap: Boolean(output.sourcemap)
		});
		return { code: result.code, map: result.map ?? null };
	}
};

const backendTarget = process.env.BOXBOX_BACKEND_URL || 'http://127.0.0.1:8080';

export default defineConfig({
	// The palette worker's first import would otherwise reload the page mid-selection.
	optimizeDeps: { include: ['@material/material-color-utilities'] },
	server: {
		proxy: {
			'/api': {
				target: backendTarget,
				// Keep the browser's Host header so the backend's same-origin check
				// (auth + websocket) sees Origin matching Host instead of the proxy target.
				changeOrigin: false,
				ws: true
			},
			'/health': {
				target: backendTarget,
				changeOrigin: false
			}
		}
	},
	plugins: [
		lucideSprite(),
		minifyClient,
		tailwindcss(),
		sveltekit({
			preprocess: vitePreprocess(),

			csp: {
				mode: 'hash',
				directives: {
					'default-src': ['self'],
					'script-src': ['self'],
					'style-src': ['self', 'unsafe-inline'],
					'font-src': ['self', 'data:'],
					'img-src': ['self', 'data:', 'blob:'],
					'media-src': ['self', 'blob:'],
					'frame-src': ['self', 'blob:'],
					'worker-src': ['self', 'blob:'],
					'connect-src': ['self', 'ws:', 'wss:'],
					'object-src': ['none'],
					'base-uri': ['self'],
					'form-action': ['self']
				}
			},

			// Static adapter for single-container Docker deployment
			// Frontend is embedded in Go binary via go:embed
			adapter: adapter({
				pages: 'build',
				assets: 'build',
				fallback: 'index.html', // SPA fallback for client-side routing
				precompress: true, // Generate .gz and .br files
				strict: false // Don't fail on dynamic routes
			})
		})
	],
	build: {
		rolldownOptions: {
			output: {
				// Group initial dependencies to limit request queues; editors stay lazy.
				// Kit's bootstrap must keep its dynamic runtime import so it can set the payload first.
				codeSplitting: {
					groups: [
						{
							name: 'app',
							test: /\0boxbox-lucide(?:-factory|:)|node_modules[\\/](?!\.bun[\\/]|@sveltejs[\\/]kit[\\/])|[\\/]src[\\/]lib[\\/]/,
							tags: ['$initial']
						}
					]
				}
			}
		}
	}
});
