<script lang="ts">
	import { resolve } from "$app/paths";
	import CheckCheck from "$icon/check-check";
	import Cog from "$icon/cog";
	import Glasses from "$icon/glasses";
	import Inbox from "$icon/inbox";
	import Mail from "$icon/mail";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import type { ReadFilter } from "./types";

	interface Props {
		readFilter?: ReadFilter;
		// nothing left to read, so the button offers the opposite action
		allRead?: boolean;
		onMarkAll?: (read: boolean) => void;
	}

	let { readFilter = "inbox", allRead = false, onMarkAll }: Props = $props();
</script>

<div class="flex items-center justify-between gap-4">
	<div class="flex items-center gap-2">
		<ButtonGroup>
			<Button
				href={resolve("/notifications?read=inbox" as "/")}
				{...segmentProps(readFilter === "inbox")}
				size="small"
				icon={Inbox}
			>
				Inbox
			</Button>
			<Button
				href={resolve("/notifications?read=unread" as "/")}
				{...segmentProps(readFilter === "unread")}
				size="small"
				icon={Glasses}
			>
				Unread
			</Button>
		</ButtonGroup>

		<Button
			variant="ghost"
			size="small"
			icon={allRead ? Mail : CheckCheck}
			onclick={() => onMarkAll?.(!allRead)}
		>
			<span class="hidden sm:inline">
				{allRead ? "Mark all as unread" : "Mark all read"}
			</span>
		</Button>
	</div>

	<Button
		variant="ghost"
		size="small"
		icon={Cog}
		href={resolve("/settings/notifications" as "/")}
	>
		<span class="hidden md:inline">Preferences</span>
	</Button>
</div>
