<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import {
		announcement,
		blog,
		changelog,
		social
	} from "#lib/components/landing/stories/fixtures.ts";
	import { frame } from "#lib/components/landing/stories/frame.ts";
	import UpdateCard from "#lib/components/landing/updates/UpdateCard.svelte";

	const { Story } = defineMeta({
		title: "Landing/Visuals/UpdateCard",
		component: UpdateCard,
		tags: ["autodocs"],
		decorators: [frame({ width: 340 })]
	});
</script>

<Story name="Social" args={{ update: social }} />
<Story name="Blog" args={{ update: blog }} />
<Story name="Changelog" args={{ update: changelog }} />
<Story name="Announcement" args={{ update: announcement }} />
