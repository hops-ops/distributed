export type TradeOfferItem = Readonly<{
	itemId: string;
	name: string;
	quantity: number;
}>;

export type TradeState = Readonly<{
	tradeId: string | null;
	partnerName: string | null;
	mine: readonly TradeOfferItem[];
	theirs: readonly TradeOfferItem[];
	myLocked: boolean;
	theirLocked: boolean;
	myConfirmed: boolean;
	theirConfirmed: boolean;
	status: 'idle' | 'open' | 'locked' | 'completed' | 'cancelled';
}>;

export type InventoryItem = Readonly<{
	id: string;
	name: string;
	quantity: number;
	slot: number;
	icon?: string;
}>;

export type InventoryState = Readonly<{
	slots: number;
	items: readonly InventoryItem[];
}>;

export type WalletState = Readonly<{
	currency: string;
	balance: number;
	pending: number;
}>;
