<script lang="ts">
	import { resolve } from "$app/paths";
	import SmilePlus from "$icon/smile-plus";
	import { formatCount, pluralize } from "#lib/format.ts";
	import { profileIdentifier } from "#lib/api/identity.ts";
	import Reaction from "#lib/components/reaction/Reaction.svelte";
	import {
		ORDERED_REACTION_KINDS,
		reactorNames,
		type ReactionGroup,
		type ReactionKind
	} from "#lib/components/reaction/reactions.ts";
	import Avatar from "#lib/components/ui/Avatar.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";

	interface Props {
		reactions: ReactionGroup[];
		viewerDid?: string;
		ontoggle?: (kind: ReactionKind) => void;
		pending: ReadonlySet<ReactionKind>;
		failed: ReadonlySet<ReactionKind>;
		canAdd?: boolean;
		onopen?: () => void;
	}

	let {
		reactions,
		viewerDid,
		ontoggle,
		pending,
		failed,
		canAdd = false,
		onopen
	}: Props = $props();

	let dropdown = $state<ReturnType<typeof Dropdown>>();
	let mode = $state<"list" | "pick">("list");
	let switching = false;

	// the menu item hugs its content, so the row inside it has to fill the item
	const item = "py-xs text-foreground-default [&>span]:w-full";
	const row = "flex w-full items-center gap-sm";

	const total = $derived(reactions.reduce((sum, group) => sum + group.count, 0));

	const reactors = $derived(
		reactions
			.flatMap((group) =>
				group.users.map((user, index) => ({
					key: `${group.kind}-${user.did}-${index}`,
					kind: group.kind,
					user,
					mine: user.did === viewerDid
				}))
			)
			.toSorted((a, b) => Number(b.mine) - Number(a.mine))
	);

	const title = $derived(
		reactions.map((reaction) => `${reaction.kind} ${reactorNames(reaction)}`).join("\n")
	);

	const reactedKinds = $derived(
		new Set(reactions.filter((group) => group.isReacted).map((group) => group.kind))
	);

	const startPicking = () => {
		switching = true;
		dropdown?.hideMenu();
	};

	const pick = (kind: ReactionKind) => {
		ontoggle?.(kind);
		dropdown?.hideMenu();
	};

	const onOpenChange = (open: boolean) => {
		if (open) {
			onopen?.();
			return;
		}
		if (switching) {
			switching = false;
			mode = "pick";
			dropdown?.showMenu();
			return;
		}
		mode = "list";
	};
</script>

<Dropdown
	bind:this={dropdown}
	variant="button"
	size="small"
	label={pluralize(total, "reaction", "reactions")}
	triggerClass="shadow-none"
	menuClass={mode === "pick" ? "w-fit" : "w-80 p-none"}
	{title}
	{onOpenChange}
>
	{#snippet trigger()}
		<span class="flex items-center gap-1 typography-paragraph-large leading-none">
			{#each reactions as reaction (reaction.kind)}
				<span>{reaction.kind}</span>
			{/each}
		</span>
		<span class="typography-paragraph-small leading-none">{formatCount(total)}</span>
	{/snippet}

	{#if mode === "pick"}
		<div class="grid grid-cols-4">
			{#each ORDERED_REACTION_KINDS as kind (kind)}
				<Button
					data-kind={kind}
					variant="ghost"
					class="[--btn-radius:0.25rem]"
					aria-label={`React with ${kind}`}
					aria-pressed={reactedKinds.has(kind)}
					disabled={pending.has(kind)}
					onclick={() => pick(kind)}
				>
					<span class="typography-paragraph-regular leading-none">{kind}</span>
				</Button>
			{/each}
		</div>
	{:else}
		<div class="flex flex-col">
			<div class="flex flex-col gap-sm p-sm">
				<p class="typography-paragraph-small font-medium text-foreground-muted">
					{pluralize(total, "reaction", "reactions")}
				</p>
				<div class="flex flex-wrap items-center gap-2xs">
					{#if canAdd && ontoggle}
						<Button
							size="small"
							square
							icon={SmilePlus}
							class="shadow-none"
							aria-label="Add reaction"
							onclick={startPicking}
						/>
					{/if}
					{#each reactions as reaction (reaction.kind)}
						<Reaction
							{reaction}
							ontoggle={ontoggle ? () => ontoggle(reaction.kind) : undefined}
							pending={pending.has(reaction.kind)}
							failed={failed.has(reaction.kind)}
						/>
					{/each}
				</div>
			</div>
			<Separator />
			<ul class="flex max-h-72 flex-col overflow-y-auto p-2xs">
				{#each reactors as reactor (reactor.key)}
					<li>
						{#if reactor.mine && ontoggle}
							<!-- removing your reaction keeps the list open on what's left -->
							<DropdownItem
								class={item}
								closeOnClick={false}
								disabled={pending.has(reactor.kind)}
								onclick={() => ontoggle(reactor.kind)}
							>
								<span class={row}>
									<Avatar
										did={reactor.user.did}
										handle={reactor.user.handle}
										size="large"
									/>
									<span class="flex min-w-0 flex-1 flex-col">
										<span class="typography-paragraph-regular">You</span>
										<span
											class="typography-paragraph-small text-foreground-muted"
										>
											Tap to remove
										</span>
									</span>
									<span class="typography-heading-4 leading-none"
										>{reactor.kind}</span
									>
								</span>
							</DropdownItem>
						{:else}
							{@const path = profileIdentifier(reactor.user.handle, reactor.user.did)}
							<DropdownItem href={resolve(`/${path}` as "/")} class={item}>
								<span class={row}>
									<Avatar
										did={reactor.user.did}
										handle={reactor.user.handle}
										size="large"
									/>
									<span
										class="min-w-0 flex-1 truncate typography-paragraph-regular"
										title={reactor.user.handle}
									>
										{reactor.user.handle}
									</span>
									<span class="typography-heading-4 leading-none"
										>{reactor.kind}</span
									>
								</span>
							</DropdownItem>
						{/if}
					</li>
				{/each}
			</ul>
		</div>
	{/if}
</Dropdown>
