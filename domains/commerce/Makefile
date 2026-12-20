# The host compiles these documents again against its own role grants.
DISTRIBUTED ?= cargo run --quiet --locked -p distributed_cli --bin distributed --
OUT ?= ../../target/commerce

.PHONY: build check queries

build: queries
	cd js && npm run build

check: queries
	cargo test --locked -p distributed_domain_commerce --all-features
	cd js && npm test

queries:
	mkdir -p "$(OUT)"
	cargo run --locked --quiet -p distributed_domain_commerce --all-features --example commerce_manifest > "$(OUT)/manifest.json"
	$(DISTRIBUTED) client --manifest "$(OUT)/manifest.json" --surface commerce --documents 'graphql/*.graphql' --out "$(OUT)/client"
