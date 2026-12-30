import {
  createBuilder,
  createSchema,
  number,
  relationships,
  string,
  table,
} from "@rocicorp/zero";

// The tables of ../../schema.sql.
const items = table("items")
  .columns({ id: string(), ownerID: string().from("owner_id"), title: string() })
  .primaryKey("id");

const feedItems = table("feedItems")
  .from("feed_items")
  .columns({ id: string(), feedID: string().from("feed_id"), title: string() })
  .primaryKey("id");

const projectMembers = table("projectMembers")
  .from("project_members")
  .columns({ projectID: string().from("project_id"), userID: string().from("user_id") })
  .primaryKey("projectID", "userID");

const tasks = table("tasks")
  .columns({ id: string(), projectID: string().from("project_id"), title: string() })
  .primaryKey("id");

const rankedItems = table("rankedItems")
  .from("ranked_items")
  .columns({
    id: string(),
    ownerID: string().from("owner_id"),
    priority: number(),
    title: string(),
  })
  .primaryKey("id");

const taskRelationships = relationships(tasks, ({ many }) => ({
  members: many({
    sourceField: ["projectID"],
    destField: ["projectID"],
    destSchema: projectMembers,
  }),
}));

export const schema = createSchema({
  tables: [items, feedItems, projectMembers, tasks, rankedItems],
  relationships: [taskRelationships],
});

export const zql = createBuilder(schema);

export type Context = { userID: string };

declare module "@rocicorp/zero" {
  interface DefaultTypes {
    schema: typeof schema;
    context: Context;
  }
}
