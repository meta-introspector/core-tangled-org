<script lang="ts">
	import { routePath } from "$lib/routes";
	import CircleDot from "$icon/circle-dot";
	import CircleX from "$icon/circle-x";
	import Plus from "$icon/plus";
	import Button from "$lib/components/ui/Button.svelte";
	import ButtonGroup, { segmentProps } from "$lib/components/ui/ButtonGroup.svelte";
	import IssueSearch from "./IssueSearch.svelte";
	import { formatCount } from "$lib/format";

	interface Props {
		ownerHandle: string;
		repoName: string;
		state: "open" | "closed";
		openCount: number;
		closedCount: number;
	}

	let { ownerHandle, repoName, state, openCount, closedCount }: Props = $props();

	const base = $derived(`/${ownerHandle}/${repoName}/issues`);
</script>

<!--
	this grid has the same layout as the appview: group, search, new. on a mobile
	screen, the search spans the full row width alone, while the group and the new
	button share the row below it.
-->
<div class="grid grid-cols-[auto_1fr_auto] gap-2">
	<div class="col-span-3 sm:col-span-1 sm:col-start-2">
		<IssueSearch />
	</div>

	<ButtonGroup class="sm:row-start-1">
		<!-- TODO: connect the state filter navigation -->
		<Button
			href={routePath(`${base}?state=open`)}
			{...segmentProps(state === "open")}
			size="small"
			icon={CircleDot}
		>
			<span>
				<span class="hidden sm:inline">{formatCount(openCount)}</span>
				Open
			</span>
		</Button>
		<Button
			href={routePath(`${base}?state=closed`)}
			{...segmentProps(state === "closed")}
			size="small"
			icon={CircleX}
		>
			<span>
				<span class="hidden sm:inline">{formatCount(closedCount)}</span>
				Closed
			</span>
		</Button>
	</ButtonGroup>

	<!-- TODO: point at the new issue route after it exists -->
	<Button
		href={routePath(`${base}/new`)}
		variant="primary"
		size="small"
		icon={Plus}
		class="col-start-3 row-start-2 sm:row-start-1"
	>
		New
	</Button>
</div>
