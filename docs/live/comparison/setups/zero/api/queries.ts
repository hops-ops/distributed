import { defineQueries, defineQuery } from "@rocicorp/zero";
import { zql } from "./schema.ts";

// The permission rule is in the queries: `ctx` comes from the verified token on
// the server, so a client cannot ask for the rows of another user.
export const queries = defineQueries({
  /** W1, W2, W6, W8 and W9: the rows the user owns. */
  myItems: defineQuery(({ ctx }) => zql.items.where("ownerID", ctx.userID)),
  /** W3: one feed for everybody. */
  feed: defineQuery(() => zql.feedItems.where("feedID", "public")),
  /** W4: the tasks of the user's projects. */
  myTasks: defineQuery(({ ctx }) =>
    zql.tasks.whereExists("members", (member) => member.where("userID", ctx.userID)),
  ),
  /** W5: the user's ten rows of highest priority. */
  myTopItems: defineQuery(({ ctx }) =>
    zql.rankedItems.where("ownerID", ctx.userID).orderBy("priority", "desc").limit(10),
  ),
  /** W7: all 100 of the user's ranked rows. */
  myRankedItems: defineQuery(({ ctx }) =>
    zql.rankedItems.where("ownerID", ctx.userID).orderBy("priority", "desc"),
  ),
});
