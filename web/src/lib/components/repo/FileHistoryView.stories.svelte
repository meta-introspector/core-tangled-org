<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent } from "storybook/test";
	import FileHistoryView from "#lib/components/repo/FileHistoryView.svelte";
	import type { CommitSummary } from "#lib/components/repo/types.ts";

	const commit = (index: number, when: string): CommitSummary => ({
		hash: `${String(index).padStart(8, "0")}56789abcdef0123456789abcdef01234567`.slice(0, 40),
		shortHash: String(index).padStart(8, "0"),
		subject: `commit number ${index}`,
		body: index === 1 ? "a longer explanation hidden behind the disclosure." : "",
		authorName: "alice",
		authorEmail: "alice@tangled.org",
		when
	});

	const commits = [
		commit(1, "2026-08-29T09:00:00Z"),
		commit(2, "2026-08-22T09:00:00Z"),
		commit(3, "2026-07-30T09:00:00Z"),
		commit(4, "2026-07-14T09:00:00Z"),
		commit(5, "2026-07-02T09:00:00Z")
	];
	const flakeHistory: [author: string, day: string, subject: string, hasBody: boolean][] = [
		["nasso", "2026-11-09", "nix: add rustc to cargo-nix app runtime inputs", false],
		["Lewis", "2026-11-04", "flake.nix: unset nix C flags link", true],
		["Seongmin Lee", "2026-11-03", "*: remove legacy go knotmirror impl", true],
		[
			"dawn",
			"2026-11-02",
			"nix/pkgs: patch attic-server to delete store paths from a cache",
			true
		],
		[
			"dawn",
			"2026-11-02",
			"flake,nix/pkgs: build a nixos image with 6 vCPUs and 8 GiB of memory for bigger workflows",
			true
		],
		["dawn", "2026-11-02", "nix: run tranquil-gate's tests in its build", true],
		["dawn", "2026-11-02", "nix: build every rust package per crate with crate2nix", true],
		["dawn", "2026-11-02", "nix: build docs and blog from their own dir and web/src", true],
		["dawn", "2026-11-02", "nix: build go packages from the dirs their imports reach", true],
		[
			"dawn",
			"2026-11-02",
			"nix: regenerate Cargo.nix with a pinned crate2nix and check it in ci",
			true
		],
		[
			"Anirudh Oppiliappan",
			"2026-10-30",
			"all: remove the legacy appview and knotserver",
			true
		],
		[
			"Anirudh Oppiliappan",
			"2026-10-27",
			"blog: check links in ci, serve llms.txt and markdown, add seo metadata",
			true
		],
		["Anirudh Oppiliappan", "2026-10-27", "merge eti/uyqluo into next-dev", true],
		[
			"dawn",
			"2026-10-26",
			"flake.nix,localinfra: run localinfra on a pds build with the signup route",
			true
		],
		[
			"Seongmin Lee",
			"2026-10-26",
			"flake: overlay to fix wrangler build on aarch64-darwin",
			true
		],
		["Seongmin Lee", "2026-10-26", "nix: rename gitmirror to knotmirror", true],
		["Seongmin Lee", "2026-10-26", "contrib,flake,nix: remove nixos vm setup", true],
		[
			"dawn",
			"2026-10-26",
			"{cmd/cilogs,nix,flake}: run the ci logs ssh server as its own service",
			true
		],
		[
			"dawn",
			"2026-10-24",
			"nix/pkgs: resolve nixpkgs in the alpine and almalinux images to the nixpkgs they are built from",
			true
		],
		[
			"dawn",
			"2026-10-24",
			"nix/microvm: give the nixos image's nixpkgs registry entry its rev and add unstable",
			true
		],
		["dawn", "2026-10-24", "gix-imara-diff: vendor `gix-imara-diff` 0.2.2", true],
		[
			"eti",
			"2026-10-23",
			"localinfra/pds: apply the theme patch to the nix pds and share it with the dockerfile",
			true
		],
		["dawn", "2026-10-22", "flake: fix localinfra's go builds in the linux dev shell", true],
		[
			"eti",
			"2026-10-21",
			"nix: build ogre's timeless fonts and copy them in the devshell",
			true
		],
		[
			"dawn",
			"2026-10-21",
			"nix: only build our own go packages with 1.26.10, not all of nixpkgs",
			true
		],
		[
			"dawn",
			"2026-10-21",
			"nix: build go with 1.26.10 so it refuses the leaked emudhra intermediates",
			true
		],
		["dawn", "2026-10-19", "nix: add the sitesd package and module", true],
		["Anirudh Oppiliappan", "2026-10-18", "wip: rework blog", true],
		["dawn", "2026-10-14", "nix: let the localinfra app link cargo builds on macos", true],
		["dawn", "2026-10-14", "nix: add corepack to the devshell", true],
		["dawn", "2026-10-14", "nix: use node 26 in the devshell", true],
		[
			"dawn",
			"2026-10-14",
			"e2e: run the browser tests with the chromium the nix app provides",
			true
		],
		["dawn", "2026-10-14", "localinfra: add a process-compose stack without containers", true],
		[
			"dawn",
			"2026-10-09",
			"flake.nix: keep the system command line tools from shadowing nix tools in the dev shell",
			true
		],
		["dawn", "2026-10-09", "spindle: backfill with an embedded hydrant instead of tap", true],
		["Anirudh Oppiliappan", "2026-10-08", "docs: rebuild with astro starlight", true],
		["eti", "2026-10-07", "nix/pkgs: fetch timeless sans into the web static files", true],
		["Seongmin Lee", "2026-10-06", "gitmirror: git sync", true],
		["dawn", "2026-09-24", "migrator: add the batch importer service and nix module", true],
		["oppiliappan", "2026-09-22", "nix: package and module for tranquil-gate", false],
		[
			"dawn",
			"2026-09-15",
			"flake.nix,nix/rust-src: use per-package sources instead of a shared source",
			true
		],
		[
			"dawn",
			"2026-09-12",
			"all: fix formatting, lint errors and the storybook test project",
			true
		],
		["Seongmin Lee", "2026-09-12", "bobbin,crates,flake.nix,gitmirror,knot2: fmt", true],
		["Seongmin Lee", "2026-09-12", "nix: package gitmirror via crate2nix", true],
		[
			"Seongmin Lee",
			"2026-09-12",
			"api/org_tangled: add hand-written lexicon extensions",
			true
		],
		["Seongmin Lee", "2026-09-12", "api,cmd,flake: generate org.tangled bindings", true],
		["Seongmin Lee", "2026-09-12", "api: generate `org.tangled` as `api/org_tangled`", true],
		["Seongmin Lee", "2026-09-12", "nix: add gitmirror", true],
		["Seongmin Lee", "2026-09-12", "gitmirror: remove stupid gRPC", true],
		["Seongmin Lee", "2026-09-12", "gitmirror: introduce gitmirror", true]
	];
	const skeletonCommits: CommitSummary[] = flakeHistory.map(
		([author, day, subject, hasBody], index) => ({
			...commit(index + 1, `${day}T09:00:00Z`),
			subject,
			body: hasBody ? "Signed-off-by: " + author : "",
			authorName: author,
			authorEmail: `${author.toLowerCase().replaceAll(" ", ".")}@tangled.org`,
			...(author === "Lewis"
				? {
						authorDid: "did:plc:oystercafe",
						authorHandle: "oyster.cafe",
						signature: "verified" as const
					}
				: {})
		})
	);
	const onPageChange = fn();
	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const grouped = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByRole("heading", { name: /Version history of/ })).toBeVisible();
		await expect(canvas.getByRole("heading", { name: "August 2026" })).toBeVisible();
		await expect(canvas.getByRole("heading", { name: "July 2026" })).toBeVisible();

		await expect(canvas.getByTitle("src/lib/index.ts")).toBeVisible();
		const view = canvas.getByRole("link", { name: "View file" });
		await expect(view).toHaveAttribute("href", "/alice/tangled/blob/main/src/lib/index.ts");

		await expect(canvas.getAllByRole("button", { name: /^Copy SHA / })).toHaveLength(
			commits.length
		);
	};

	const paged = async ({ canvas }: PlayContext) => {
		const next = canvas.getByRole("button", { name: "Next page" });
		await userEvent.click(next);
		await expect(onPageChange).toHaveBeenCalledWith(2);
	};

	const bodyExpand = async ({ canvas }: PlayContext) => {
		const toggle = canvas.getAllByRole("button", { name: "Toggle commit body" })[0];
		await expect(canvas.queryByText(/a longer explanation/)).toBeNull();
		await userEvent.click(toggle);
		await expect(toggle).toHaveAttribute("aria-expanded", "true");
		await expect(canvas.getAllByText(/a longer explanation/).length).toBeGreaterThan(0);
	};

	const emptyHistory = async ({ canvas }: PlayContext) => {
		await expect(canvas.getByText("No commits touch this file at main.")).toBeVisible();
		await expect(canvas.queryByRole("navigation", { name: "Pagination" })).toBeNull();
	};

	const { Story } = defineMeta({
		title: "Repo/FileHistoryView",
		component: FileHistoryView,
		tags: ["autodocs"],
		args: {
			ownerHandle: "alice",
			repoName: "tangled",
			ref: "main",
			path: "src/lib/index.ts",
			commits,
			page: 1,
			pageCount: 1,
			onPageChange
		}
	});
</script>

<Story name="Grouped by month" play={grouped} />
<Story
	name="Skeleton fixture"
	globals={{ a11y: { manual: true } }}
	args={{ ref: "master", path: "flake.nix", commits: skeletonCommits, pageCount: 2 }}
/>
<Story name="Paginated" args={{ pageCount: 4 }} play={paged} />
<Story name="Expandable body" play={bodyExpand} />
<Story name="Empty history" args={{ commits: [] }} play={emptyHistory} />
