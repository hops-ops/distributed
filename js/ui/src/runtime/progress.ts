import type { CourseState } from './models.js';

export function courseProgress(course: CourseState): Readonly<{
	completed: number;
	total: number;
	ratio: number;
	percent: number;
}> {
	let completed = 0;
	let total = 0;
	for (const courseModule of course.modules) {
		for (const lesson of courseModule.lessons) {
			total += 1;
			if (lesson.completed) completed += 1;
		}
	}
	const ratio = total === 0 ? 0 : completed / total;
	return { completed, total, ratio, percent: Math.round(ratio * 100) };
}

export function moduleProgress(course: CourseState, moduleId: string): ReturnType<typeof courseProgress> {
	const courseModule = course.modules.find((entry) => entry.id === moduleId);
	if (courseModule === undefined) return { completed: 0, total: 0, ratio: 0, percent: 0 };
	return courseProgress({ ...course, modules: [courseModule] });
}
