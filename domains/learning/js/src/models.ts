export type Lesson = Readonly<{
	id: string;
	title: string;
	completed: boolean;
}>;

export type CourseModule = Readonly<{
	id: string;
	title: string;
	lessons: readonly Lesson[];
}>;

export type CourseState = Readonly<{
	courseId: string;
	title: string;
	modules: readonly CourseModule[];
	certificateId: string | null;
	completedAt: string | null;
}>;
