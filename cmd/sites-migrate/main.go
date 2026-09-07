package main

import (
	"context"
	"database/sql"
	"encoding/json"
	"flag"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"strings"

	appviewdb "tangled.org/core/appview/db"
	"tangled.org/core/cmd/sites-migrate/emit"
	tlog "tangled.org/core/log"

	_ "github.com/mattn/go-sqlite3"
)

var (
	dbPath      = flag.String("db", "appview.db", "path to the appview SQLite database")
	outFile     = flag.String("out", "/tmp/sites-migrate.sql", "where to write the emitted SQL")
	validate    = flag.Bool("validate", false, "compare source and D1 row counts, exiting non-zero on any mismatch")
	d1Name      = flag.String("d1", "tangled-sites", "D1 database name for wrangler d1 execute")
	wranglerDir = flag.String("wrangler-dir", "", "directory that owns the wrangler config; empty resolves to <repo-root>/sites")
)

func main() {
	flag.Usage = func() {
		fmt.Fprintf(os.Stderr, "Usage: sites-migrate [flags]\n\n")
		fmt.Fprintf(os.Stderr, "Emits literal SQL reconstructing the sites tables in D1 from the appview SQLite.\n\n")
		flag.PrintDefaults()
	}
	flag.Parse()

	ctx := context.Background()
	logger := tlog.New("sites-migrate")
	ctx = tlog.IntoContext(ctx, logger)

	db, err := appviewdb.Make(ctx, *dbPath)
	if err != nil {
		logger.Error("opening appview database", "path", *dbPath, "err", err)
		os.Exit(1)
	}
	defer db.Close()

	sqlFile, counts, err := buildSQL(ctx, db)
	if err != nil {
		logger.Error("reading source database", "err", err)
		os.Exit(1)
	}

	if err := os.WriteFile(*outFile, []byte(sqlFile), 0o644); err != nil {
		logger.Error("writing output", "path", *outFile, "err", err)
		os.Exit(1)
	}
	logger.Info("wrote migration SQL", "path", *outFile, "bytes", len(sqlFile))

	if *validate {
		if err := checkParity(ctx, counts, *d1Name, *wranglerDir); err != nil {
			logger.Error("parity check failed", "err", err)
			os.Exit(1)
		}
		logger.Info("parity check passed")
	}
}

func buildSQL(ctx context.Context, db *appviewdb.DB) (string, map[string]int, error) {
	claims, err := readClaims(ctx, db)
	if err != nil {
		return "", nil, err
	}
	repos, err := readSiteRepos(ctx, db)
	if err != nil {
		return "", nil, err
	}
	siteConfigs, err := readRepoSites(ctx, db)
	if err != nil {
		return "", nil, err
	}
	deploys, err := readSiteDeploys(ctx, db)
	if err != nil {
		return "", nil, err
	}

	var b strings.Builder
	b.WriteString("PRAGMA foreign_keys = OFF;\n")
	b.WriteString("DELETE FROM site_deploys;\n")
	b.WriteString("DELETE FROM repo_sites;\n")
	b.WriteString("DELETE FROM site_repos;\n")
	b.WriteString("DELETE FROM domain_claims;\n\n")

	emit.Insert(&b, "INSERT INTO domain_claims (did, domain, deleted) VALUES ", claims)
	emit.Insert(&b, "INSERT INTO site_repos (repo_did, owner_did, name, rkey, knot) VALUES ", repos)
	emit.Insert(&b, "INSERT INTO repo_sites (repo_did, branch, dir, is_index, created, updated) VALUES ", siteConfigs)
	emit.Insert(&b, "INSERT INTO site_deploys (repo_did, branch, dir, commit_sha, status, trigger, error, created_at) VALUES ", deploys)
	return b.String(), map[string]int{
		"domain_claims": len(claims),
		"site_repos":    len(repos),
		"repo_sites":    len(siteConfigs),
		"site_deploys":  len(deploys),
	}, nil
}

func readClaims(ctx context.Context, db *appviewdb.DB) ([][]emit.Cell, error) {
	rows, err := db.QueryContext(ctx, `SELECT did, domain, deleted FROM domain_claims`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out [][]emit.Cell
	for rows.Next() {
		var did, domain string
		var deleted sql.NullString
		if err := rows.Scan(&did, &domain, &deleted); err != nil {
			return nil, err
		}
		cell := emit.Cell{Nil: true}
		if deleted.Valid {
			cell = emit.Cell{V: deleted.String}
		}
		out = append(out, []emit.Cell{{V: did}, {V: domain}, cell})
	}
	return out, rows.Err()
}

func readSiteRepos(ctx context.Context, db *appviewdb.DB) ([][]emit.Cell, error) {
	rows, err := db.QueryContext(ctx, `
		SELECT r.repo_did, r.did, r.name, r.rkey, r.knot
		FROM repos r
		JOIN repo_sites rs ON rs.repo_did = r.repo_did
		WHERE r.repo_did IS NOT NULL AND r.repo_did != ''
	`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out [][]emit.Cell
	for rows.Next() {
		var repoDid, did, name, rkey, knot string
		if err := rows.Scan(&repoDid, &did, &name, &rkey, &knot); err != nil {
			return nil, err
		}
		out = append(out, []emit.Cell{{V: repoDid}, {V: did}, {V: name}, {V: rkey}, {V: knot}})
	}
	return out, rows.Err()
}

func readRepoSites(ctx context.Context, db *appviewdb.DB) ([][]emit.Cell, error) {
	rows, err := db.QueryContext(ctx, `SELECT repo_did, branch, dir, is_index, created, updated FROM repo_sites`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out [][]emit.Cell
	for rows.Next() {
		var repoDid, branch, dir, created, updated string
		var isIndex int
		if err := rows.Scan(&repoDid, &branch, &dir, &isIndex, &created, &updated); err != nil {
			return nil, err
		}
		out = append(out, []emit.Cell{
			{V: repoDid},
			{V: branch},
			{V: dir},
			{Num: true, Int: int64(isIndex)},
			{V: created},
			{V: updated},
		})
	}
	return out, rows.Err()
}

func readSiteDeploys(ctx context.Context, db *appviewdb.DB) ([][]emit.Cell, error) {
	rows, err := db.QueryContext(ctx, `SELECT repo_did, branch, dir, commit_sha, status, trigger, error, created_at FROM site_deploys`)
	if err != nil {
		return nil, err
	}
	defer rows.Close()
	var out [][]emit.Cell
	for rows.Next() {
		var repoDid, branch, dir, sha, status, trigger, errMsg, createdAt string
		if err := rows.Scan(&repoDid, &branch, &dir, &sha, &status, &trigger, &errMsg, &createdAt); err != nil {
			return nil, err
		}
		out = append(out, []emit.Cell{{V: repoDid}, {V: branch}, {V: dir}, {V: sha}, {V: status}, {V: trigger}, {V: errMsg}, {V: createdAt}})
	}
	return out, rows.Err()
}

func resolveSitesDir() (string, error) {
	dir, err := os.Getwd()
	if err != nil {
		return "", err
	}
	for {
		if _, err := os.Stat(filepath.Join(dir, "go.mod")); err == nil {
			return filepath.Join(dir, "sites"), nil
		}
		parent := filepath.Dir(dir)
		if parent == dir {
			return "", fmt.Errorf("no go.mod found above the working directory")
		}
		dir = parent
	}
}

func checkParity(ctx context.Context, src map[string]int, d1Name, dir string) error {
	tables := []string{"domain_claims", "site_repos", "repo_sites", "site_deploys"}
	for _, table := range tables {
		dst, err := d1Count(ctx, d1Name, table, dir)
		if err != nil {
			return err
		}
		fmt.Printf("%-16s source=%d d1=%d\n", table, src[table], dst)
		if src[table] != dst {
			return fmt.Errorf("%s: source=%d d1=%d", table, src[table], dst)
		}
	}
	return nil
}

func d1Count(ctx context.Context, d1Name, table, dir string) (int, error) {
	if dir == "" {
		resolved, err := resolveSitesDir()
		if err != nil {
			return 0, err
		}
		dir = resolved
	}
	cmd := exec.CommandContext(ctx, "npx", "wrangler", "d1", "execute", d1Name, "--remote", "--json",
		"--command", "SELECT COUNT(*) AS n FROM "+table)
	cmd.Dir = dir
	out, err := cmd.CombinedOutput()
	if err != nil {
		return 0, fmt.Errorf("wrangler d1 execute failed: %v: %s", err, strings.TrimSpace(string(out)))
	}

	var results []struct {
		Results []struct {
			N int64 `json:"n"`
		} `json:"results"`
	}
	if err := json.Unmarshal(out, &results); err != nil {
		return 0, fmt.Errorf("decoding wrangler output %q: %w", strings.TrimSpace(string(out)), err)
	}
	if len(results) == 0 || len(results[0].Results) == 0 {
		return 0, fmt.Errorf("no results from wrangler for %s", table)
	}
	return int(results[0].Results[0].N), nil
}
