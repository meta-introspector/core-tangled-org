<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Search from "$icon/search";
	import Mail from "$icon/mail";
	import Tag from "$icon/tag";
	import Button from "./Button.svelte";
	import Input from "./Input.svelte";
	import User from "./User.svelte";
	import type { InputTag } from "./inputField";

	const { Story } = defineMeta({
		title: "UI/Input",
		component: Input,
		tags: ["autodocs"],
		argTypes: {
			size: {
				control: { type: "inline-radio" },
				options: ["small", "regular", "large"]
			},
			error: { control: "boolean" },
			disabled: { control: "boolean" },
			loading: { control: "boolean" },
			rich: { control: "boolean" },
			commitOn: {
				control: { type: "inline-check" },
				options: ["enter", "space", "comma"]
			},
			placeholder: { control: "text" }
		},
		args: {
			size: "regular",
			error: false,
			disabled: false,
			loading: false,
			rich: false,
			placeholder: "Placeholder"
		}
	});
</script>

<script lang="ts">
	let topics = $state<InputTag[]>([{ value: "svelte" }, { value: "motion" }]);
	let filters = $state<InputTag[]>([
		{ field: "author", value: "eti", color: "info" },
		{ field: "label", value: "needs-review", color: "warning" }
	]);
	let entered = $state<InputTag[]>([{ value: "svelte" }]);
	let spaced = $state<InputTag[]>([{ value: "motion" }]);
	let phrases = $state<InputTag[]>([{ value: "needs a review" }]);
	let reviewers = $state<InputTag[]>([{ value: "eti.tf" }]);
	let capped = $state<InputTag[]>([{ value: "one" }, { value: "two" }]);

	const people = [
		"eti.tf",
		"oppi.li",
		"icyphox.sh",
		"seongmin.bsky.social",
		"akshay.tangled.sh",
		"nikhil.tangled.sh"
	].map((handle) => ({ value: handle }));
</script>

<Story name="Default" />
<Story name="Focus" args={{ autofocus: true }} />
<Story name="Filled" args={{ value: "Filled value" }} />
<Story name="Error" args={{ error: true, value: "Invalid value" }} />
<Story name="Disabled" args={{ disabled: true, value: "Can't edit this" }} />
<Story name="Loading" args={{ loading: true, value: "Checking..." }} />
<Story name="With left icon" args={{ iconLeft: Search, placeholder: "Search" }} />
<Story name="With right icon" args={{ iconRight: Mail, placeholder: "you@example.com" }} />

<!-- 32, 36, and 40 pixels are the same heights Button draws for its small, medium, and large
     sizes. this lets the two components align in a row. -->
<Story name="Sizes" asChild>
	<div class="flex items-center gap-3">
		<Input size="small" placeholder="Small" />
		<Input size="regular" placeholder="Medium" />
		<Input size="large" placeholder="Large" />
	</div>
</Story>

<!-- the icon uses the gap set by the size variant, the same as in Button. -->
<Story name="Icon sizes" asChild>
	<div class="flex items-center gap-3">
		<Input size="small" iconLeft={Search} placeholder="Small" />
		<Input size="regular" iconLeft={Search} placeholder="Medium" />
		<Input size="large" iconLeft={Search} placeholder="Large" />
	</div>
</Story>

<Story name="With Button" asChild>
	<div class="flex flex-col items-start gap-3">
		{#each ["small", "regular", "large"] as const as s (s)}
			<div class="flex items-center gap-2">
				<Input size={s} placeholder="Repository name" />
				<Button size={s}>Create</Button>
			</div>
		{/each}
	</div>
</Story>

<!-- in rich mode, the Enter key commits the draft. the Backspace key highlights the last chip,
     and a second press of Backspace removes it. -->
<Story name="Rich" asChild>
	<div class="max-w-md">
		<Input
			rich
			bind:tags={topics}
			label="Topics"
			placeholder="Add a topic"
			hint="Enter adds · Backspace removes"
		/>
	</div>
</Story>

<!-- a `field` value on a tag renders as a dim prefix, and that is sufficient to make the same
     array of tags read as a filter bar. -->
<Story name="Rich filters" asChild>
	<div class="max-w-lg">
		<Input
			rich
			bind:tags={filters}
			iconLeft={Search}
			label="Filters"
			placeholder="Filter issues"
			commitOn={["enter", "comma"]}
		/>
	</div>
</Story>

<!-- `commitOn` sets what turns a draft into a chip. space suits tags of one word, and comma suits
     values that can hold spaces. the same characters also split a pasted value, so a paste of
     "a, b" gives two chips in the comma field, but only one chip in the space field. -->
<Story name="Rich commit keys" asChild>
	<div class="flex max-w-md flex-col gap-4">
		<Input
			rich
			bind:tags={entered}
			label="Enter"
			placeholder="Enter adds"
			hint="commitOn: enter"
		/>
		<Input
			rich
			bind:tags={spaced}
			commitOn={["space", "enter"]}
			label="Space"
			placeholder="Space adds"
			hint="commitOn: space, enter"
		/>
		<Input
			rich
			bind:tags={phrases}
			commitOn={["comma", "enter"]}
			label="Comma"
			placeholder="Comma adds"
			hint="commitOn: comma, enter — a value can hold spaces"
		/>
	</div>
</Story>

<!-- the point of the `tag` snippet: a chip can render anything, here a typeahead over
     User.svelte. any tag already picked drops out of the suggestion list. -->
<Story name="Rich user typeahead" asChild>
	<div class="max-w-md">
		<Input
			rich
			bind:tags={reviewers}
			suggestions={people}
			label="Reviewers"
			placeholder="Add a reviewer"
			hint="Pick from the list, or type a handle"
			emptyLabel="No one left to add"
		>
			{#snippet tag(t)}
				<User handle={t.value} size="regular" link={false} />
			{/snippet}
			{#snippet suggestion(t)}
				<User handle={t.value} size="regular" link={false} />
			{/snippet}
		</Input>
	</div>
</Story>

<!-- `maxTags` shows a counter and turns away further drafts. `validate` checks the rest. both
     cross-fade their reason over the hint, then restore the hint after a moment. -->
<Story name="Rich limits" asChild>
	<div class="max-w-md">
		<Input
			rich
			bind:tags={capped}
			maxTags={4}
			hint="Up to four, 12 characters each"
			placeholder="Add a tag"
			validate={(v) => (v.length <= 12 ? true : "Keep it under 12 characters")}
		/>
	</div>
</Story>

<!-- the box uses the same recipe either way, so the size range and the states carry over. -->
<Story name="Rich sizes" asChild>
	<div class="flex max-w-md flex-col gap-3">
		{#each ["small", "regular", "large"] as const as s (s)}
			<Input
				rich
				size={s}
				iconLeft={Tag}
				tags={[{ value: "svelte" }, { value: "tailwind" }]}
				placeholder={s}
			/>
		{/each}
	</div>
</Story>

<Story name="Rich states" asChild>
	<div class="flex max-w-md flex-col gap-3">
		<Input rich error tags={[{ value: "bad-input" }]} placeholder="Add a tag" />
		<Input
			rich
			disabled
			tags={[{ value: "locked" }, { value: "read-only" }]}
			placeholder="Add a tag"
		/>
		<Input rich loading tags={[{ value: "checking" }]} placeholder="Add a tag" />
	</div>
</Story>
