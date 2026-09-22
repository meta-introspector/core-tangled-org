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
	validate    = flag.Bool("validate", false, "compare source, emitted and D1 row counts after -apply, or on an existing D1")
	apply       = flag.Bool("apply", false, "import into an empty D1 via wrangler d1 execute --file")
	remote      = flag.Bool("remote", false, "with -apply, target the remote D1 database instead of the local one")
	local       = flag.Bool("local", false, "target the local D1 database: -validate defaults to the remote one, and -local overrides -remote")
	yes         = flag.Bool("yes", false, "required with -apply: confirm the target D1 import")
	d1Name      = flag.String("d1", "tangled-sites", "D1 database name for wrangler d1 execute")
	wranglerDir = flag.String("wrangler-dir", "", "directory that owns the wrangler config; empty resolves to <repo-root>/sites")
)

var inserts = []struct {
	table string
	head  string
	read  func(context.Context, *appviewdb.DB) ([][]emit.Cell, error)
}{
	{"domain_claims", "INSERT INTO domain_claims (did, domain, deleted) VALUES ", readClaims},
	{"site_repos", "INSERT INTO site_repos (repo_did, owner_did, name, rkey, knot) VALUES ", readSiteRepos},
	{"repo_sites", "INSERT INTO repo_sites (repo_did, branch, dir, is_index, created, updated) VALUES ", readRepoSites},
	{"site_deploys", "INSERT INTO site_deploys (repo_did, branch, dir, commit_sha, status, trigger, error, created_at) VALUES ", readSiteDeploys},
}

func main() {
	flag.Usage = func() {
		fmt.Fprintf(os.Stderr, "Usage: sites-migrate [flags]\n\n")
		fmt.Fprintf(os.Stderr, "Emits literal SQL reconstructing the sites tables in D1 from the appview SQLite.\n\n")
		flag.PrintDefaults()
	}
	flag.Parse()

	if *apply && !*yes {
		fmt.Fprintln(os.Stderr, "-apply requires -yes: confirm the D1 import")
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

	targetRemote := *remote && !*local
	if *apply {
		if err := emptyImportTarget(func(table string) (int, error) {
			return d1Count(ctx, *d1Name, table, *wranglerDir, !targetRemote)
		}); err != nil {
			logger.Error("refusing to overwrite an existing D1 database", "err", err)
			os.Exit(1)
		}
		if err := applySQL(ctx, *outFile, *d1Name, *wranglerDir, targetRemote); err != nil {
			logger.Error("applying migration SQL", "path", *outFile, "err", err)
			os.Exit(1)
		}
		logger.Info("applied migration SQL", "path", *outFile, "d1", *d1Name, "remote", targetRemote)
	}

	if *validate {
		emitted, err := countEmitted(*outFile)
		if err != nil {
			logger.Error("counting emitted rows", "path", *outFile, "err", err)
			os.Exit(1)
		}
		validateLocal := *local || (*apply && !targetRemote)
		if err := checkParity(ctx, counts, emitted, *d1Name, *wranglerDir, validateLocal); err != nil {
			logger.Error("parity check failed", "err", err)
			os.Exit(1)
		}
		logger.Info("parity check passed")
	}

}

func emptyImportTarget(count func(table string) (int, error)) error {
	for _, in := range inserts {
		n, err := count(in.table)
		if err != nil {
			return err
		}
		if n != 0 {
			return fmt.Errorf("%s contains %d row(s); import requires an empty D1", in.table, n)
		}
	}
	return nil
}

func buildSQL(ctx context.Context, db *appviewdb.DB) (string, map[string]int, error) {
	var b strings.Builder
	b.WriteString("-- Import into an empty D1; existing claims and site state must not be replaced.\n")

	counts := make(map[string]int, len(inserts))
	for _, in := range inserts {
		rows, err := in.read(ctx, db)
		if err != nil {
			return "", nil, err
		}
		emit.Insert(&b, in.head, rows)
		counts[in.table] = len(rows)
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

// countEmitted re-reads the script so -validate checks the file, not the slices.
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

// wrangler d1 --file: one transaction, and the trimmer strips bare BEGIN/COMMIT
func applySQL(ctx context.Context, path, d1Name, dir string, remote bool) error {
	target := "--local"
	if remote {
		target = "--remote"
	}
	_, err := wranglerD1(ctx, dir, d1Name, "--file", path, "--yes", target)
	return err
}

func wranglerD1(ctx context.Context, dir string, args ...string) ([]byte, error) {
	cmdDir, err := sitesDir(dir)
	if err != nil {
		return nil, err
	}
	cmd := exec.CommandContext(ctx, "npx", append([]string{"wrangler", "d1", "execute"}, args...)...)
	cmd.Dir = cmdDir
	out, err := cmd.CombinedOutput()
	if err != nil {
		return nil, fmt.Errorf("wrangler d1 execute failed: %v: %s", err, strings.TrimSpace(string(out)))
	}
	return out, nil
}

func sitesDir(dir string) (string, error) {
	if dir != "" {
		return dir, nil
	}
	cwd, err := os.Getwd()
	if err != nil {
		return "", err
	}
	for root := cwd; ; root = filepath.Dir(root) {
		if _, err := os.Stat(filepath.Join(root, "go.mod")); err == nil {
			return filepath.Join(root, "sites"), nil
		}
		if filepath.Dir(root) == root {
			return "", fmt.Errorf("no go.mod found above the working directory")
		}
	}
}

func checkParity(ctx context.Context, src, emitted map[string]int, d1Name, dir string, local bool) error {
	dropped := src["repo_sites"] - src["site_repos"]
	if dropped > 0 {
		fmt.Printf("note: %d repo_sites row(s) have no repos row and are not emitted\n", dropped)
	}
	for _, in := range inserts {
		table := in.table
		if emitted[table] != src[table] {
			return fmt.Errorf("%s: source read %d row(s) but the emitted script carries %d", table, src[table], emitted[table])
		}
		dst, err := d1Count(ctx, d1Name, table, dir, local)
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

func d1Count(ctx context.Context, d1Name, table, dir string, local bool) (int, error) {
	target := "--remote"
	if local {
		target = "--local"
	}
	out, err := wranglerD1(ctx, dir, d1Name, target, "--json", "--yes",
		"--command", "SELECT COUNT(*) AS n FROM "+table)
	if err != nil {
		return 0, err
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
