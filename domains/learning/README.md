# Courses, enrollment, lesson progress and certificates

Use the published course catalog and combine it with the viewer’s enrollment. Resolve protected lesson content after checking access on the server.

The Rust package is `distributed_domain_learning`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `user` using the original model permissions.

- [CourseOutline](graphql/CourseOutline.graphql)
- [MyCertificates](graphql/MyCertificates.graphql)
- [MyEnrollments](graphql/MyEnrollments.graphql)

The npm package `@hops-ops/distributed-domain-learning` exports the GraphQL files under `./graphql/*.graphql`. Import `CertificateBadge`, `CourseOutline`, `CourseProgressBar`, `LessonCompleteButton` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/learning check` from the repository root.
