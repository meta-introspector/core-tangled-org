<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import { feed, trending } from "#lib/components/timeline/samples.ts";
	import TimelineView from "#lib/components/timeline/TimelineView.svelte";
	import { installPendingOnboarding } from "#storybook/pendingOnboarding.ts";
	import { serviceAuth } from "#storybook/respond.ts";

	const { Story } = defineMeta({
		title: "Timeline/TimelineView",
		component: TimelineView,
		tags: ["autodocs"],
		// the rails are full-height and sticky, so the view wants the whole canvas
		parameters: { layout: "fullscreen", auth: true },
		args: {
			feed,
			trending,
			followingOnly: false,
			signedIn: true,
			basePath: "/timeline"
		}
	});
</script>

<!-- the /timeline route: global feed, both rails, toggle on show -->
<Story name="Global" />

<Story name="Following" args={{ followingOnly: true }} />

<Story
	name="Onboarding nudge"
	args={{ onboardingNudge: true }}
	beforeEach={installPendingOnboarding}
	parameters={{ auth: { respond: serviceAuth } }}
	play={async ({ canvas }) => {
		await expect(await canvas.findByTestId("onboardingNudge")).toBeVisible();
	}}
/>

<!-- signed out drops the toggle, and the inbox rail asks you to log in -->
<Story name="Signed out" args={{ signedIn: false }} parameters={{ auth: false }} />

<!-- the homescreen at /, where the toggle has to stay on the root route -->
<Story name="Homescreen" args={{ basePath: "/" }} />

<Story
	name="Switching to following"
	args={{ basePath: "/" }}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: { url: new URL("http://localhost/") },
				navigating: { to: { url: new URL("http://localhost/?following=true") } }
			}
		}
	}}
	play={async ({ canvas }) => {
		await expect(canvas.getByRole("link", { name: "Following" })).toHaveAttribute(
			"data-variant",
			"default"
		);
		await expect(canvas.getByRole("link", { name: "Global" })).toHaveAttribute(
			"data-variant",
			"ghost"
		);
	}}
/>

<Story name="Empty" args={{ feed: [], trending: [] }} />

<!-- nobody you follow has been busy, but trending still has something to say -->
<Story name="Following empty" args={{ followingOnly: true, feed: [] }} />

<!-- loading state with pending feed and trending skeletons -->
<Story
	name="Loading"
	args={{
		feed: new Promise(() => {}),
		trending: new Promise(() => {})
	}}
/>
