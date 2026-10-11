<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Pencil from "$icon/pencil";
	import Rss from "$icon/rss";
	import TriangleAlert from "$icon/triangle-alert";
	import DropdownItem from "$lib/components/ui/DropdownItem.svelte";
	import MoreMenu from "$lib/components/ui/MoreMenu.svelte";

	const { Story } = defineMeta({
		title: "UI/MoreMenu",
		component: MoreMenu,
		tags: ["autodocs"]
	});
</script>

<!-- The secondary actions of a thing behind one ellipsis: a Dropdown with a settled
	trigger. `label` is required and names the subject, since a page full of rows that
	all say "More actions" leaves a screen reader nothing to tell them apart. -->
<Story name="Default" asChild>
	<div class="flex justify-end">
		<MoreMenu label="More actions for @alice">
			<DropdownItem icon={Rss} href="/">RSS feed</DropdownItem>
			<DropdownItem icon={TriangleAlert} danger>Report user</DropdownItem>
		</MoreMenu>
	</div>
</Story>

<!-- `buttonVariant` matches the trigger to the buttons it sits next to. -->
<Story name="Trigger variants" asChild>
	<div class="flex justify-end gap-sm">
		<MoreMenu label="More actions, ghost trigger" buttonVariant="ghost">
			<DropdownItem icon={Pencil}>Edit</DropdownItem>
		</MoreMenu>
		<MoreMenu label="More actions, default trigger" buttonVariant="default">
			<DropdownItem icon={Pencil}>Edit</DropdownItem>
		</MoreMenu>
	</div>
</Story>
