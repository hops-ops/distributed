DOMAINS := $(patsubst %/graphql,%,$(wildcard */graphql))

.PHONY: build check queries

build queries:
	@set -e; for domain in $(DOMAINS); do $(MAKE) -C "$$domain" $@; done

check: queries
	cargo test --locked --all-features -p 'distributed_domain_*' -p distributed_identity -p distributed_assets -p distributed_toolkit -p distributed_game_toolkit
	npm test
	npm test --prefix commerce/js
