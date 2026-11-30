<script lang="ts">
	import { dev } from "$app/env";
	import { page } from "$app/state";
	import OverviewIcon from "$icon/overview";
	import Book from "$icon/book";
	import Star from "$icon/star";
	import StringIcon from "$icon/string";
	import Shield from "$icon/shield";
	import Gear from "$icon/gear";
	import Tabs, { type TabDef } from "#lib/components/ui/Tabs.svelte";
	import type { ProfileCounts } from "#lib/components/profile/types.ts";

	interface Props {
		actor: string;
		active: string;
		counts: ProfileCounts;
		organization?: boolean;
		settings?: boolean;
		layered?: boolean;
	}

	let {
		actor,
		active,
		counts,
		organization = false,
		settings = false,
		layered = false
	}: Props = $props();

	const hrefFor = (id: string) => {
		const query = new URLSearchParams([
			...(id === "overview" ? [] : [["tab", id]]),
			...(dev && page.url.searchParams.get("preview") === "organization"
				? [["preview", "organization"]]
				: [])
		]).toString();
		return `/${actor}${query ? `?${query}` : ""}`;
	};

	const tabs = $derived<TabDef[]>(
		organization
			? [
					{
						id: "overview",
						label: "Overview",
						icon: OverviewIcon,
						href: hrefFor("overview")
					},
					{
						id: "repos",
						label: "Repositories",
						icon: Book,
						count: counts.repos,
						href: hrefFor("repos")
					},
					...(settings
						? [
								{
									id: "settings",
									label: "Settings",
									icon: Gear,
									href: hrefFor("settings")
								}
							]
						: [])
				]
			: [
					{
						id: "overview",
						label: "Overview",
						icon: OverviewIcon,
						href: hrefFor("overview")
					},
					{
						id: "repos",
						label: "Repositories",
						icon: Book,
						count: counts.repos,
						href: hrefFor("repos")
					},
					{
						id: "starred",
						label: "Starred",
						icon: Star,
						count: counts.stars,
						href: hrefFor("starred")
					},
					{
						id: "strings",
						label: "Strings",
						icon: StringIcon,
						count: counts.strings,
						href: hrefFor("strings")
					},
					{ id: "vouches", label: "Vouches", icon: Shield, href: hrefFor("vouches") }
				]
	);
</script>

<Tabs {tabs} {active} {layered} label="profile sections" />
