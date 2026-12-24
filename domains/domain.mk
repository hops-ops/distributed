DOMAIN := $(notdir $(CURDIR))
SURFACE ?= $(DOMAIN)
CRATE ?= distributed_domain_$(DOMAIN)
DISTRIBUTED ?= cargo run --quiet --locked -p distributed_cli --bin distributed --
OUT ?= ../../target/domains/$(DOMAIN)

.PHONY: build check queries

build: queries
	cd js && npm run build

check: queries
	cargo test --locked -p $(CRATE) --all-features
	cd js && npm test

queries:
	mkdir -p "$(OUT)"
	cargo run --locked --quiet -p $(CRATE) --features graphql --example $(DOMAIN)_manifest > "$(OUT)/manifest.json"
	$(DISTRIBUTED) client --manifest "$(OUT)/manifest.json" --surface $(SURFACE) --documents 'graphql/*.graphql' --out "$(OUT)/client"
