<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import ProfileTabs from "#lib/components/profile/ProfileTabs.svelte";

	const { Story } = defineMeta({ title: "Bones/ProfileTabs" });
</script>

<Story name="Skeleton fixture" asChild>
	<ProfileTabs
		actor="oppi.li"
		active="repos"
		counts={{ repos: 70, stars: 791, strings: 51, followers: 722, following: 193, vouches: 0 }}
	/>
</Story>
