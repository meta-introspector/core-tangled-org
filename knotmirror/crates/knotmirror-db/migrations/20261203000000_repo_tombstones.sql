alter table repos
    add column refs_deleted boolean not null default false,
    add column account_inactive boolean not null default false;
