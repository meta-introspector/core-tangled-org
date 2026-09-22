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
	validate    = flag.Bool("validate", false, "compare source, emitted and D1 row counts, exiting non-zero on any mismatch")
	apply       = flag.Bool("apply", false, "execute the emitted SQL against D1 via wrangler d1 execute --file")
	remote      = flag.Bool("remote", false, "with -apply, target the remote D1 database instead of the local one")
	yes         = flag.Bool("yes", false, "required with -apply: confirm that the emitted script wipes every row of all four tables")
	d1Name      = flag.String("d1", "tangled-sites", "D1 database name for wrangler d1 execute")
	wranglerDir = flag.String("wrangler-dir", "", "directory that owns the wrangler config; empty resolves to <repo-root>/sites")
)

// One insert head per table: the emitted script and the row counts -validate
// reads back out of it come from the same list.
var inserts = []struct {
	table string
	head  string
}{
	{"domain_claims", "INSERT INTO domain_claims (did, domain, deleted) VALUES "},
	{"site_repos", "INSERT INTO site_repos (repo_did, owner_did, name, rkey, knot) VALUES "},
	{"repo_sites", "INSERT INTO repo_sites (repo_did, branch, dir, is_index, created, updated) VALUES "},
	{"site_deploys", "INSERT INTO site_deploys (repo_did, branch, dir, commit_sha, status, trigger, error, created_at) VALUES "},
}

func main() {
	flag.Usage = func() {
		fmt.Fprintf(os.Stderr, "Usage: sites-migrate [flags]\n\n")
		fmt.Fprintf(os.Stderr, "Emits literal SQL reconstructing the sites tables in D1 from the appview SQLite.\n\n")
		flag.PrintDefaults()
	}
	flag.Parse()

	if *apply && !*yes {
		fmt.Fprintf(os.Stderr, "-apply requires -yes: the emitted script deletes every row of domain_claims, site_repos, repo_sites and site_deploys before loading the source snapshot\n")
		os.Exit(1)
	}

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
		emitted, err := countEmitted(*outFile)
		if err != nil {
			logger.Error("counting emitted rows", "path", *outFile, "err", err)
			os.Exit(1)
		}
		if err := checkParity(ctx, counts, emitted, *d1Name, *wranglerDir); err != nil {
			logger.Error("parity check failed", "err", err)
			os.Exit(1)
		}
		logger.Info("parity check passed")
	}

	if *apply {
		if err := applySQL(ctx, *outFile, *d1Name, *wranglerDir, *remote); err != nil {
			logger.Error("applying migration SQL", "path", *outFile, "err", err)
			os.Exit(1)
		}
		logger.Info("applied migration SQL", "path", *outFile, "d1", *d1Name, "remote", *remote)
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

	rows := map[string][][]emit.Cell{
		"domain_claims": claims,
		"site_repos":    repos,
		"repo_sites":    siteConfigs,
		"site_deploys":  deploys,
	}

	var b strings.Builder
	b.WriteString("-- WARNING: deletes every row of domain_claims, site_repos, repo_sites\n")
	b.WriteString("-- and site_deploys before loading the appview snapshot below.\n")
	b.WriteString("PRAGMA foreign_keys = OFF;\n")
	b.WriteString("DELETE FROM site_deploys;\n")
	b.WriteString("DELETE FROM repo_sites;\n")
	b.WriteString("DELETE FROM site_repos;\n")
	b.WriteString("DELETE FROM domain_claims;\n\n")

	counts := make(map[string]int, len(inserts))
	for _, in := range inserts {
		emit.Insert(&b, in.head, rows[in.table])
		counts[in.table] = len(rows[in.table])
	}
	return b.String(), counts, nil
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

// countEmitted re-reads the written script and counts the rows each table's
// INSERT statements carry, so -validate has a source for the row counts that
// does not come from the slices it is meant to check.
func countEmitted(path string) (map[string]int, error) {
	content, err := os.ReadFile(path)
	if err != nil {
		return nil, err
	}

	counts := make(map[string]int, len(inserts))
	for _, line := range strings.Split(string(content), "\n") {
		for _, in := range inserts {
			if strings.HasPrefix(line, in.head) {
				counts[in.table]++
			}
		}
	}
	return counts, nil
}

// applySQL hands the emitted script to `wrangler d1 execute --file`, which D1
// runs as one transaction: the local path splits the file and passes the
// statements to D1's batch API, and --remote uploads the file to the D1 import
// endpoint, which rolls the database back if the load fails. --command gets
// neither treatment, so the load must never go that way.
func applySQL(ctx context.Context, path, d1Name, dir string, remote bool) error {
	cmdDir, err := sitesDir(dir)
	if err != nil {
		return err
	}

	args := []string{"wrangler", "d1", "execute", d1Name, "--file", path, "--yes"}
	if remote {
		args = append(args, "--remote")
	} else {
		args = append(args, "--local")
	}

	cmd := exec.CommandContext(ctx, "npx", args...)
	cmd.Dir = cmdDir
	out, err := cmd.CombinedOutput()
	if err != nil {
		return fmt.Errorf("wrangler d1 execute failed: %v: %s", err, strings.TrimSpace(string(out)))
	}
	return nil
}

// sitesDir resolves the directory that owns the wrangler config.
func sitesDir(dir string) (string, error) {
	if dir != "" {
		return dir, nil
	}
	return resolveSitesDir()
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

func checkParity(ctx context.Context, src, emitted map[string]int, d1Name, dir string) error {
	dropped := src["repo_sites"] - src["site_repos"]
	if dropped > 0 {
		fmt.Printf("note: %d repo_sites row(s) have no repos row and are not emitted\n", dropped)
	}
	for _, in := range inserts {
		table := in.table
		if emitted[table] != src[table] {
			return fmt.Errorf("%s: source read %d row(s) but the emitted script carries %d", table, src[table], emitted[table])
		}
		dst, err := d1Count(ctx, d1Name, table, dir)
		if err != nil {
			return err
		}
		fmt.Printf("%-16s source=%d emitted=%d d1=%d\n", table, src[table], emitted[table], dst)
		if src[table] != dst {
			return fmt.Errorf("%s: source=%d d1=%d", table, src[table], dst)
		}
	}
	return nil
}

func d1Count(ctx context.Context, d1Name, table, dir string) (int, error) {
	cmdDir, err := sitesDir(dir)
	if err != nil {
		return 0, err
	}
	cmd := exec.CommandContext(ctx, "npx", "wrangler", "d1", "execute", d1Name, "--remote", "--json", "--yes",
		"--command", "SELECT COUNT(*) AS n FROM "+table)
	cmd.Dir = cmdDir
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
