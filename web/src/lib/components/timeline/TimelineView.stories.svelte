<script module lang="ts">
	import type { ComponentProps } from "svelte";
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import MockAuthProvider from "$lib/components/testing/MockAuthProvider.svelte";
	import { feed, trending } from "./mock";
	import TimelineView from "./TimelineView.svelte";

	const { Story } = defineMeta({
		title: "Timeline/TimelineView",
		component: TimelineView,
		tags: ["autodocs"],
		render: template,
		// the rails are full-height and sticky, so the view wants the whole canvas
		parameters: { layout: "fullscreen" },
		args: {
			feed,
			trending,
			followingOnly: false,
			signedIn: true,
			basePath: "/timeline"
		}
	});
</script>

<!-- the cards reach for auth context, and the rail follows the story's signed-in state -->
{#snippet template(args: ComponentProps<typeof TimelineView>)}
	<MockAuthProvider signedIn={args.signedIn ?? true}>
		<TimelineView {...args} />
	</MockAuthProvider>
{/snippet}

<!-- the /timeline route: global feed, both rails, toggle on show -->
<Story name="Global" />

<Story name="Following" args={{ followingOnly: true }} />

<!-- signed out drops the toggle, and the inbox rail asks you to log in -->
<Story name="Signed out" args={{ signedIn: false }} />

<!-- the homescreen at /, where the toggle has to stay on the root route -->
<Story name="Homescreen" args={{ basePath: "/" }} />

<Story name="Empty" args={{ feed: [], trending: [] }} />

<!-- nobody you follow has been busy, but trending still has something to say -->
<Story name="Following empty" args={{ followingOnly: true, feed: [] }} />
