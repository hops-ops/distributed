# Search indexes and projection adapters

Mount a SearchProjector on the event stream and choose a SearchIndex implementation. The host owns its search endpoint, query language and result permissions. This domain has no GraphQL table or browser package.

Use `distributed_domain_discovery::search` for the adapters. Run `cargo test -p distributed_domain_discovery` and `cargo test -p distributed_toolkit --test search` from the repository root.
