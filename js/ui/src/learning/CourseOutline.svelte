<script lang="ts">
	import CourseProgressBar from './CourseProgressBar.svelte';
	import LessonCompleteButton from './LessonCompleteButton.svelte';
	import type { CourseState } from '../runtime/models.js';
	import type { UiClient } from '../runtime/types.js';

	let {
		client,
		course
	}: {
		client?: UiClient;
		course: CourseState;
	} = $props();
</script>

<section class="dui dui-card dui-stack" aria-labelledby="dui-course-title">
	<h2 id="dui-course-title">{course.title}</h2>
	<CourseProgressBar {course} />
	{#each course.modules as courseModule (courseModule.id)}
		<section class="dui-stack" aria-labelledby="mod-{courseModule.id}">
			<h3 id="mod-{courseModule.id}">{courseModule.title}</h3>
			<ul class="dui-stack" style="list-style:none;padding:0;margin:0">
				{#each courseModule.lessons as lesson (lesson.id)}
					<li class="dui-row">
						<span>{lesson.title}</span>
						<LessonCompleteButton {client} {course} lessonId={lesson.id} />
					</li>
				{/each}
			</ul>
		</section>
	{/each}
</section>
