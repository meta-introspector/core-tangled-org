import type { Cookies } from "@sveltejs/kit";
import type { RepoDiffFile } from "#lib/api/repoDiff.ts";

export type DiffFold = "expanded" | "collapsed";

export const COOKIE = "tangled.diffFold";

const LARGE_FILE_CHANGES = 1000;

const LOCK_FILES = new Set([
	"bun.lock",
	"bun.lockb",
	"Cargo.lock",
	"composer.lock",
	"deno.lock",
	"flake.lock",
	"Gemfile.lock",
	"go.sum",
	"gradle.lockfile",
	"mix.lock",
	"npm-shrinkwrap.json",
	"package-lock.json",
	"Package.resolved",
	"packages.lock.json",
	"pdm.lock",
	"Pipfile.lock",
	"pnpm-lock.yaml",
	"Podfile.lock",
	"poetry.lock",
	"pubspec.lock",
	"uv.lock",
	"yarn.lock"
]);

const parseDiffFold = (raw: string | null | undefined): DiffFold | undefined =>
	raw === "expanded" || raw === "collapsed" ? raw : undefined;

export const cookieDiffFold = (cookies: Pick<Cookies, "get">): DiffFold | undefined =>
	parseDiffFold(cookies.get(COOKIE));

export const foldsByDefault = (file: Pick<RepoDiffFile, "name" | "stat">): boolean =>
	LOCK_FILES.has(file.name.slice(file.name.lastIndexOf("/") + 1)) ||
	file.stat.insertions + file.stat.deletions > LARGE_FILE_CHANGES;
