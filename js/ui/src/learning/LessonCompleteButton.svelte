<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { CourseState } from '../runtime/models.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		lessonId,
		course
	}: {
		client?: UiClient;
		lessonId: string;
		course: CourseState;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(bindDomainStore(resolved, 'learning', course));
	onDestroy(() => live.destroy());

	const lesson = $derived(
		live.value.modules.flatMap((courseModule) => courseModule.lessons).find((entry) => entry.id === lessonId)
	);

	async function complete() {
		await live.store.mutate(
			'learning.completeLesson',
			{ lessonId },
			(state) => ({
				...state,
				modules: state.modules.map((courseModule) => ({
					...courseModule,
					lessons: courseModule.lessons.map((entry) =>
						entry.id === lessonId ? { ...entry, completed: true } : entry
					)
				}))
			}),
			{ authorize: authorize(resolved) }
		);
	}
</script>

<div class="dui dui-row">
	<button
		class="dui-btn dui-btn-primary"
		type="button"
		disabled={lesson?.completed ?? false}
		onclick={complete}
	>
		{lesson?.completed ? 'Completed' : 'Mark complete'}
	</button>
	{#if live.error}<span class="dui-error" role="alert">{live.error.message}</span>{/if}
</div>
