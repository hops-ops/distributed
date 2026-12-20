<script lang="ts">
	import { onDestroy } from 'svelte';

	import { authorize, bindDomainStore } from '../runtime/bind.js';
	import { resolveUiClient } from '../runtime/context.js';
	import type { CourseState } from '../runtime/models.js';
	import { OptimisticStore } from '../runtime/optimistic-store.js';
	import { createOptimisticRuneStore } from '../runtime/rune-store.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		lessonId,
		course,
		store
	}: {
		client?: UiClient;
		lessonId: string;
		course: CourseState;
		store?: OptimisticStore<CourseState>;
	} = $props();

	const resolved = resolveUiClient(client);
	const live = createOptimisticRuneStore(store ?? bindDomainStore(resolved, 'learning', course));
	onDestroy(() => live.destroy());
	$effect(() => {
		if (store === undefined) live.store.replaceConfirmed(course);
	});

	const lesson = $derived(
		live.value.modules.flatMap((courseModule) => courseModule.lessons).find((entry) => entry.id === lessonId)
	);

	async function complete() {
		const id = lessonId;
		await live.store.mutate(
			'learning.completeLesson',
			{ lessonId: id },
			(state) => ({
				...state,
				modules: state.modules.map((courseModule) => ({
					...courseModule,
					lessons: courseModule.lessons.map((entry) =>
						entry.id === id ? { ...entry, completed: true } : entry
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
