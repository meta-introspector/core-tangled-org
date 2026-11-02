<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { tangled } from "#fixtures/identities.ts";
	import Avatar, { avatarSizeNames } from "#lib/components/ui/Avatar.svelte";

	// `full` takes its size from the layout, so it has nothing to show in a ramp
	const scale = avatarSizeNames.filter((size) => size !== "full");

	const { Story } = defineMeta({
		title: "UI/Avatar",
		component: Avatar,
		tags: ["autodocs"],
		argTypes: {
			did: { control: "text" },
			src: { control: "text" },
			handle: { control: "text" },
			size: { control: "select", options: avatarSizeNames }
		},
		args: {
			handle: "user.tld"
		}
	});
</script>

<Story name="Fallback" />
<Story name="From a did" args={{ did: tangled.did }} />
<Story name="With image" args={{ src: "https://avatars.githubusercontent.com/u/1" }} />
<Story name="Broken image" args={{ src: "https://example.invalid/broken.png" }} />

<Story
	name="Flagged"
	args={{
		src: "https://avatars.githubusercontent.com/u/1",
		size: "large",
		moderation: { level: "warn", target: "did:plc:flagged" }
	}}
/>
<Story
	name="Hidden"
	args={{
		src: "https://avatars.githubusercontent.com/u/1",
		size: "large",
		moderation: { level: "hide", target: "did:plc:hidden" }
	}}
/>

<Story name="Sizes" asChild>
	<div class="flex items-end gap-sm">
		{#each scale as size (size)}
			<div class="flex flex-col items-center gap-2xs">
				<Avatar handle="user.tld" {size} />
				<span class="typography-paragraph-mini text-foreground-muted">{size}</span>
			</div>
		{/each}
	</div>
</Story>
