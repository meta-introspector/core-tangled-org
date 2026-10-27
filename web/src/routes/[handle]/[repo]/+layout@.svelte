<script lang="ts">
	// the @ resets out of the profile shell, repo pages want their own header and
	// tabs instead of the profile card
	import { goto } from "$app/navigation";
	import {
		LANGUAGE_COLORS,
		LANGUAGE_COLOR_FALLBACK
	} from "#lib/components/repo/languageColors.ts";
	import type { LanguageSlice } from "#lib/components/repo/types.ts";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import KnotUpgradeBanner from "#lib/components/repo/KnotUpgradeBanner.svelte";
	import RepoChrome from "#lib/components/repo/RepoChrome.svelte";
	import Bones from "#lib/components/ui/Bones.svelte";
	import repoRepoheaderFullMetadata from "#lib/bones/repo-repoheader--full-metadata.bones.json";
	import repoRepochromeSkeletonFixture from "#lib/bones/repo-repochrome--skeleton-fixture.bones.json";
	import Error from "#lib/components/ui/Error.svelte";
	import Pending from "#lib/components/ui/Pending.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";
	import { repoCard } from "#lib/seo/og.ts";
	import type { RepoCounts, RepoInfo } from "#lib/components/repo/types.ts";

	const CUSTOM_OG_ROUTES = [
		"/issues/[rkey]",
		"/pulls/[rkey]",
		"/commit/[ref]",
		"/blob/[ref]/[...path]",
		"/tags/[tag]",
		"/pipelines/[pipeline]/workflow/[workflow]"
	];

	let { children, data } = $props();

	// a refetch keeps the last counts on screen, so the numbers change in place and skip the skeleton
	const repoKey = $derived(`${page.params.handle}/${page.params.repo}`);
	let settled = $state<{ key: string; counts: RepoCounts } | null>(null);
	$effect(() => {
		const key = repoKey;
		let active = true;
		void Promise.resolve(data.counts)
			.then((counts) => {
				if (active) settled = { key, counts };
			})
			.catch(() => {});
		return () => {
			active = false;
		};
	});
	// nothing awaits at this level, the component holding a boundary has to render synchronously
	const counts = $derived(settled?.key === repoKey ? settled.counts : data.counts);
	const viewerStarRkey = $derived(data.viewerStarRkey);
	const viewerSubscriptionRkey = $derived(data.viewerSubscriptionRkey);
	const source = $derived(data.source);
	const knotInfo = $derived(data.knotInfo);
	const access = $derived(data.viewerAccess);

	const synchronousRepo = $derived(data.repo instanceof Promise ? null : data.repo);
	let asyncRepo = $state<RepoInfo | null>(null);
	$effect(() => {
		let active = true;
		void Promise.resolve(data.repo)
			.then((res) => {
				if (active) asyncRepo = res;
			})
			.catch(() => {});
		return () => {
			active = false;
		};
	});
	const resolvedRepo = $derived(asyncRepo ?? synchronousRepo);

	const resolvedCounts = $derived(data.counts instanceof Promise ? null : data.counts);
	// og languages live in the overview page load, other tabs have none
	const ogLanguages = $derived(
		(
			(page.data.languages instanceof Promise
				? []
				: (page.data.languages ?? [])) as LanguageSlice[]
		)
			.slice(0, 5)
			.map((language) => ({
				color: LANGUAGE_COLORS[language.name] ?? LANGUAGE_COLOR_FALLBACK,
				percentage: language.percentage
			}))
	);

	// head tags render from params on client nav so streaming never blocks the commit
	const paramFullName = $derived(
		`${decodeURIComponent(page.params.handle ?? "")}/${decodeURIComponent(page.params.repo ?? "")}`
	);
	const repoMeta = $derived(data.repo instanceof Promise ? null : data.repo);
	const metaFullName = $derived(
		repoMeta ? `${repoMeta.ownerHandle}/${repoMeta.name}` : paramFullName
	);
	const metaUrl = $derived(`${page.url.origin}/${metaFullName}`);
	const metaFullNameWithoutAt = $derived(metaFullName.replace(/^@/, ""));

	const repoOwner = $derived(
		resolvedRepo?.ownerHandle ?? decodeURIComponent(page.params.handle ?? "")
	);
	const repoName = $derived(resolvedRepo?.name ?? decodeURIComponent(page.params.repo ?? ""));
	const repoDesc = $derived(resolvedRepo?.description?.trim() || repoMeta?.description?.trim());
	const repoTitle = $derived(`${repoName} by ${repoOwner} · Tangled`);
	const repoDescription = $derived(
		repoDesc && repoDesc.length > 0
			? repoDesc
			: `Repository ${repoName} by ${repoOwner} on Tangled.`
	);
	const canonicalRepoUrl = $derived(`https://tangled.org/${repoOwner}/${repoName}`);
	// subpages (tree, blob, commits, ...) are their own documents, keep the path after the repo
	const canonicalPageUrl = $derived.by(() => {
		const rest = page.url.pathname.split("/").slice(3).join("/");
		return rest ? `${canonicalRepoUrl}/${rest}` : canonicalRepoUrl;
	});

	const softwareSchema = $derived({
		"@context": "https://schema.org",
		"@type": "SoftwareSourceCode",
		name: repoName,
		codeRepository: canonicalRepoUrl,
		author: {
			"@type": "Person",
			name: repoOwner
		},
		...(repoDesc ? { description: repoDesc } : {})
	});
	// the repo-level og defaults; pages override fields (title, card, ...) by
	// returning meta from their load, which lands here through page data
	const og = $derived({
		title: repoTitle,
		description: repoDescription,
		image:
			resolvedRepo || repoMeta
				? repoCard(
						(resolvedRepo || repoMeta)!,
						resolvedCounts,
						data.publicConfig?.ogreUrl,
						ogLanguages
					)
				: undefined,
		noindex: false,
		...page.data.meta
	});

	const isCustomOgChildRoute = $derived(
		CUSTOM_OG_ROUTES.some((route) => (page.route.id ?? "").includes(route))
	);

	const activeTab = $derived.by(() => {
		const segment = page.route.id?.split("/")[3] ?? "";
		return ["issues", "pulls", "pipelines", "settings"].includes(segment)
			? segment
			: "overview";
	});

	// the pull page is full screen view
	const bare = $derived((page.route.id ?? "").startsWith("/[handle]/[repo]/pulls/[rkey]"));
	const standalone = $derived((page.route.id ?? "").endsWith("/fork"));

	// commit and pull pages break out of the reading column, everything else
	// stays capped
	const fullWidth = $derived(
		bare ||
			(page.route.id ?? "").includes("/commit/") ||
			(page.route.id ?? "").includes("/pipelines/[pipeline]/workflow/")
	);

	// kit's HttpError is not an Error subclass, the message lives on body
	const failureLabel = (cause: unknown): string => {
		if (typeof cause === "object" && cause !== null) {
			const httpMessage = (cause as { body?: { message?: unknown } }).body?.message;
			if (typeof httpMessage === "string") return httpMessage;
			if ("message" in cause && typeof cause.message === "string") return cause.message;
		}
		return "Couldn't load this page";
	};

	// an errored boundary stays failed across route changes until reset, and these stay plain
	// flags because writing state here would retrigger the effect below
	let childrenFailed = false;
	let childrenReset: (() => void) | null = null;
	const noteFailure = (reset: () => void) => {
		childrenFailed = true;
		childrenReset = reset;
	};
	$effect(() => {
		void page.url.pathname;
		if (childrenFailed) {
			childrenFailed = false;
			childrenReset?.();
		}
	});

	// client navigation settles repo data, so the canonical redirect happens here once it lands
	$effect(() => {
		const identifier = decodeURIComponent(page.params.handle ?? "");
		const suffix = page.url.pathname.split("/").slice(2).join("/");
		const search = page.url.search;
		void Promise.resolve(data.repo)
			.then((resolved) => {
				const canonical = resolved.ownerHandle.endsWith(".invalid")
					? null
					: resolved.ownerHandle;
				if (canonical && identifier.toLowerCase() !== canonical.toLowerCase()) {
					// no leading slash: resolve takes the path verbatim. a leading one makes it a
					// route id, which drops `(group)` segments and throws on `[` in a file path
					void goto(resolve(`${canonical}/${suffix}${search}` as "/"));
				}
			})
			// failures surface through the error boundary instead
			.catch(() => {});
	});
</script>

{#if !isCustomOgChildRoute}
	<Meta
		title={og.title}
		description={og.description}
		type={og.type}
		image={og.image}
		noindex={og.noindex}
		canonical={canonicalPageUrl}
		jsonLd={softwareSchema}
	/>
{/if}
<svelte:head>
	{#if repoMeta}
		<meta name="vcs:clone" content={metaUrl} />
		<meta name="forge:summary" content={metaUrl} />
		<meta name="forge:dir" content={`${metaUrl}/tree/{ref}/{path}`} />
		<meta name="forge:file" content={`${metaUrl}/blob/{ref}/{path}`} />
		<meta name="forge:line" content={`${metaUrl}/blob/{ref}/{path}#L{line}`} />
		<meta
			name="go-import"
			content={`tangled.sh/${metaFullNameWithoutAt} git https://tangled.sh/${metaFullName}`}
		/>
		<meta
			name="go-import"
			content={`tangled.org/${metaFullNameWithoutAt} git https://tangled.org/${metaFullName}`}
		/>
	{/if}
</svelte:head>

{#if !standalone}
	{#await knotInfo then info}
		{#if info.needsUpgrade && resolvedRepo}
			<KnotUpgradeBanner reason={info.needsUpgrade} knot={resolvedRepo.knot} />
		{/if}
	{/await}
{/if}

<section
	class={standalone
		? "contents"
		: fullWidth
			? `w-full pt-xs ${bare ? "sm:pl-xs" : "sm:px-xs"}`
			: "mx-auto w-full max-w-page py-xl"}
>
	<!-- remount on navigation, svelte only paints a pending snippet when the boundary is new -->
	{#key `${page.params.handle}/${page.params.repo}`}
		{#if !standalone}
			<Pending>
				{#snippet skeleton()}
					{#if bare}
						<Bones capture={repoRepoheaderFullMetadata} />
					{:else}
						<Bones class="-mb-px" capture={repoRepochromeSkeletonFixture} />
					{/if}
				{/snippet}
				<!-- header collapses on error, the boundary below shows the full failure -->
				{#snippet failed(_error: unknown)}
					<span class="hidden"></span>
				{/snippet}
				<RepoChrome
					repo={data.repo}
					{counts}
					{viewerStarRkey}
					{viewerSubscriptionRkey}
					{source}
					{access}
					{activeTab}
					showTabs={!bare}
				/>
			</Pending>
		{/if}
		<!-- streamed rejections can't reach +error.svelte after the commit, so they land here -->
		<svelte:boundary>
			{@render children()}
			{#snippet failed(cause: unknown, reset: () => void)}
				{noteFailure(reset)}
				<div class="px-md py-2xl">
					<Error size="large" label={failureLabel(cause)} />
				</div>
			{/snippet}
		</svelte:boundary>
	{/key}
</section>
