<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import EmojiPicker from "./EmojiPicker.svelte";

	const { Story } = defineMeta({
		title: "UI/EmojiPicker",
		component: EmojiPicker,
		tags: ["autodocs"]
	});

	// the picker draws no chrome of its own: a popover supplies the border in real use
	const frame =
		"w-fit rounded-sm border border-border-default bg-background-default shadow-regular dark:shadow-none";

	const defaults = ["👍", "👎", "😆", "🎉", "🫤", "❤️", "🚀", "👀"];
</script>

<Story name="Default" asChild>
	<div class={frame}>
		<EmojiPicker onpick={(char) => console.log("picked", char)} />
	</div>
</Story>

<Story name="With a frequent row" asChild>
	<div class={frame}>
		<EmojiPicker
			frequent={defaults}
			selected={["🎉"]}
			onpick={(char) => console.log("picked", char)}
		/>
	</div>
</Story>

<Story name="Busy" asChild>
	<div class={frame}>
		<EmojiPicker busy frequent={defaults} onpick={() => {}} />
	</div>
</Story>
