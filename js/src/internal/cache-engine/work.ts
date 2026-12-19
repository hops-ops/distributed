/**
 * Counts of the cache engine's work, and of the index maintenance that feeds
 * it derived indexes, summed over every engine in the process.
 * The scaling test and benchmark read them to show that a transaction costs
 * what it changed, not what the cache holds; nothing else reads them.
 */
export const cacheEngineWork = {
	/** Full `extract()` snapshots: one pass over every record and index. */
	extracts: 0,
	/** Stored records replaced or removed. */
	recordsWritten: 0,
	/** Stored indexes replaced or removed. */
	indexesWritten: 0,
	/** Optimistic and derived operations replayed over the base graph. */
	overlayOperations: 0,
	/** Index keys handed to a reader that listed them. */
	indexKeysListed: 0,
	/** Watcher selector runs caused by a committed transaction. */
	reselections: 0,
	/**
	 * Record comparisons index maintenance made to place the rows membership
	 * holds keep listed: none for a write that changes neither a held list
	 * nor a held row, and a binary search's worth to place one.
	 */
	heldMembershipComparisons: 0
};
