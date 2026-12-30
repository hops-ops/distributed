-- The tables of ../workload.md, for the systems that read Postgres directly
-- (Zero, Hasura, Supabase). Convex has the same tables in convex/schema.ts.

create table items (
  id text primary key,
  owner_id text not null,
  title text not null
);
create index items_by_owner on items (owner_id, id);

create table feed_items (
  id text primary key,
  feed_id text not null,
  title text not null
);
create index feed_items_by_feed on feed_items (feed_id, id);

create table project_members (
  project_id text not null,
  user_id text not null,
  primary key (project_id, user_id)
);
create index project_members_by_user on project_members (user_id, project_id);

create table tasks (
  id text primary key,
  project_id text not null,
  title text not null
);
create index tasks_by_project on tasks (project_id, id);

create table ranked_items (
  id text primary key,
  owner_id text not null,
  priority integer not null,
  title text not null
);
create index ranked_items_by_owner on ranked_items (owner_id, priority desc, id);
