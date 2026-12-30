-- A streaming subscription follows a column that only grows, so a changed row
-- needs a new value in one. A writer that runs the streaming variant sets
-- `version = default`; the live query variant leaves it alone.
create sequence items_version;
alter table items add column version bigint not null default nextval('items_version');
create index items_by_owner_version on items (owner_id, version);
