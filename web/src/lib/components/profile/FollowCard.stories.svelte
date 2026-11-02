<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import FollowCard from "#lib/components/profile/FollowCard.svelte";
	import { person } from "#lib/components/profile/FollowCard.samples.ts";

	const { Story } = defineMeta({
		title: "Profile/FollowCard",
		component: FollowCard,
		tags: ["autodocs"],
		argTypes: {
			border: { control: "boolean" },
			background: { control: "boolean" }
		},
		args: {
			person,
			border: false,
			background: false
		}
	});
</script>

<!-- default: layout-only (plain), as used on the timeline -->
<Story name="Plain (timeline)" />
<Story
	name="Bordered"
	args={{ border: true, background: true, person: { ...person, isSelf: false } }}
	parameters={{ auth: true }}
/>

<Story name="With follow button" parameters={{ auth: true }}>
	{#snippet template(args)}
		<FollowCard {...args} person={{ ...person, isSelf: false }} border background />
	{/snippet}
</Story>

<!-- counts past a thousand abbreviate rather than widening the row -->
<Story
	name="Large counts"
	args={{
		person: { ...person, followers: 12_345, following: 1_200_000 },
		border: true,
		background: true
	}}
/>

<Story
	name="Long bio and pronouns"
	args={{
		person: {
			...person,
			pronouns: "she/her ".repeat(60),
			description: "A very long bio that keeps going. ".repeat(80),
			isSelf: false
		},
		border: true,
		background: true
	}}
	parameters={{ auth: true }}
/>
