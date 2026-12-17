import assert from 'node:assert/strict';
import { encode } from '../ui/node_modules/@auth/core/jwt.js';
import { waitForProjectedTodo } from './lifecycle-command-proof.mjs';

// Send the real command to the in-process SQLite service, then lose the
// response at the document boundary. The new client must recover by ID.
export async function prepareCommand(browser, origin) {
	const api = process.env.E2E_API_ORIGIN;
	assert.match(api, /^http:\/\/127\.0\.0\.1:\d+$/);
	const context = await browser.newContext();
	const page = await context.newPage();
	const name = 'authjs.session-token';
	const value = await encode({
		secret: process.env.AUTH_SECRET, salt: name,
		token: {
			sub: 'alice', accessToken: process.env.E2E_TEST_BEARER,
			expiresAt: Math.floor(Date.now() / 1000) + 3600
		}
	});
	await context.addCookies([{ url: origin, name, value, httpOnly: true }]);
	// Route the real GraphQL socket to the same loopback service as SSR.
	const chat = await context.newPage();
	await chat.addInitScript(api => {
		window.WebSocket = class extends WebSocket {
			constructor(url, protocols) {
				const endpoint = new URL(url);
				endpoint.host = new URL(api).host;
				super(endpoint, protocols);
			}
		};
	}, api);
	await chat.goto(origin + '/chat');
	const live = chat.locator('.ch-status[data-state="active"]');
	await live.waitFor();
	const draft = 'Keep this unsent message';
	await chat.locator('.ch-input').fill(draft);
	const navigation = chat.waitForEvent('framenavigated');
	await page.addInitScript(() => {
		window.addEventListener('distributed:command-outcomes', event => {
			window.recovered = event.detail;
		});
	});

	const created = Promise.withResolvers();
	const mutations = [];
	const lookups = [];
	const isCreate = request => request.postData()?.includes('todos_create');
	await page.route('**/graphql', async route => {
		const request = route.request();
		const { query, variables } = request.postDataJSON();
		if (query.includes('commandStatus')) lookups.push(variables.commandId);
		if (isCreate(request)) {
			mutations.push(variables.commandId);
			// Leave the browser fetch pending until navigation cancels it.
			created.resolve(route.fetch({ url: api + '/graphql' }));
			return;
		}
		const response = await route.fetch({ url: api + '/graphql' });
		await route.fulfill({ response });
	});
	const active = page.waitForResponse(origin + '/__distributed/program');
	await page.goto(origin + '/todos');
	await page.waitForFunction(() => !!window.__distributedReloadState);
	await active;
	const title = 'Command across deployment';
	await page.locator('#todo-title').fill(title);
	const sent = page.waitForRequest(isCreate);
	await page.getByRole('button', { name: /^add$/i }).click();
	const request = await sent;
	assert.equal(request.headers()['x-distributed-contract'], process.env.DISTRIBUTED_CLIENT_CONTRACT);
	const response = await created.promise;
	assert.ok(response.ok());
	const { data, extensions, errors } = await response.json();
	assert.ok(!errors?.length, 'the signed command must succeed');
	const { commandId, state } = extensions.distributed.command;
	assert.ok(['succeeded', 'succeeded_pending_projection', 'atomic'].includes(state));
	// Todos is @load. Ensure the replacement SSR document can see the commit.
	await waitForProjectedTodo(async timeout => {
		const result = await page.request.post(api + '/graphql', {
			timeout,
			headers: { authorization: request.headers().authorization },
			data: {
				query: 'query Proof { todos { todo_id owner_id title status } }'
			}
		});
		return result.json();
	}, data.todos_create);

	return async () => {
		try {
			await navigation;
			await live.waitFor();
			await chat.waitForFunction(value => document.querySelector('.ch-input')?.value === value, draft);
			console.log('Restored an unsent draft and reconnected the live lobby');
			await page.waitForFunction(() => !!window.recovered);
			const [outcome] = await page.evaluate(() => window.recovered);
			assert.equal(outcome.commandId, commandId);
			assert.ok(['succeeded', 'succeeded_pending_projection', 'atomic'].includes(outcome.state), 'Recovered ' + outcome.state + ', lookups: ' + lookups.length);
			await page.locator('[data-todo-id]', { hasText: title }).waitFor();
			assert.deepEqual(lookups, [commandId]);
			assert.deepEqual(mutations, [commandId]);
			console.log('Recovered one committed todo by ID without resending the command');
		} finally {
			await context.close();
		}
	};
}
