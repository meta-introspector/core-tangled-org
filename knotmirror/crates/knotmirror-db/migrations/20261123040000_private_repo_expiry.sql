create index if not exists idx_private_repos_knot_expiry
    on private_repos (knot, lease_expires_at);
