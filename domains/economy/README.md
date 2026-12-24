# Inventory, wallets, trading, auctions and stores

Use the authenticated owner for inventory and wallet reads. A trade ID selects a trade. Check participant access before exposing offers or dispatching commands. Trade settlement coordinates both participants.

The Rust package is `distributed_domain_economy`. Its `read_models()` function registers the domain rows. The reference build checks the following operations as `player` using the original model permissions.

- [MyInventory](graphql/MyInventory.graphql)
- [MyWallet](graphql/MyWallet.graphql)
- [StoreOffers](graphql/StoreOffers.graphql)
- [TradeStatus](graphql/TradeStatus.graphql)

The npm package `@hops-ops/distributed-domain-economy` exports the GraphQL files under `./graphql/*.graphql`. Import `InventoryGrid`, `TradeWindow`, `WalletBalance` from `./components` and load `./styles.css` once.

After the [shared setup](../README.md#build-and-verify), run `make -C domains/economy check` from the repository root.
