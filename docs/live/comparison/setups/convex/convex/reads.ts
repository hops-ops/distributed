import { query, type QueryCtx } from "./_generated/server";

// The permission rule is this code: every query starts from the signed-in user.
async function signedIn(ctx: QueryCtx): Promise<string> {
  const identity = await ctx.auth.getUserIdentity();
  if (identity === null) throw new Error("not signed in");
  return identity.subject;
}

/** W1, W2, W6, W8 and W9: the rows the user owns. */
export const myItems = query({
  args: {},
  handler: async (ctx) => {
    const user = await signedIn(ctx);
    const rows = await ctx.db
      .query("items")
      .withIndex("by_owner", (q) => q.eq("ownerId", user))
      .collect();
    return rows.map(({ key, title }) => ({ id: key, title }));
  },
});

/** W3: one feed for everybody. It asks for no identity, so users share its result. */
export const feed = query({
  args: {},
  handler: async (ctx) => {
    const rows = await ctx.db
      .query("feedItems")
      .withIndex("by_feed", (q) => q.eq("feedId", "public"))
      .collect();
    return rows.map(({ key, title }) => ({ id: key, title }));
  },
});

/** W4: the tasks of the user's projects. */
export const myTasks = query({
  args: {},
  handler: async (ctx) => {
    const user = await signedIn(ctx);
    const memberships = await ctx.db
      .query("projectMembers")
      .withIndex("by_user", (q) => q.eq("userId", user))
      .collect();
    const tasks = await Promise.all(
      memberships.map(({ projectId }) =>
        ctx.db
          .query("tasks")
          .withIndex("by_project", (q) => q.eq("projectId", projectId))
          .collect(),
      ),
    );
    return tasks.flat().map(({ key, title }) => ({ id: key, title }));
  },
});

/** W5: the user's ten rows of highest priority. */
export const myTopItems = query({
  args: {},
  handler: async (ctx) => {
    const user = await signedIn(ctx);
    const rows = await ctx.db
      .query("rankedItems")
      .withIndex("by_owner_priority", (q) => q.eq("ownerId", user))
      .order("desc")
      .take(10);
    return rows.map(({ key, priority, title }) => ({ id: key, priority, title }));
  },
});

/** W7: all 100 of the user's ranked rows. */
export const myRankedItems = query({
  args: {},
  handler: async (ctx) => {
    const user = await signedIn(ctx);
    const rows = await ctx.db
      .query("rankedItems")
      .withIndex("by_owner_priority", (q) => q.eq("ownerId", user))
      .order("desc")
      .collect();
    return rows.map(({ key, priority, title }) => ({ id: key, priority, title }));
  },
});
