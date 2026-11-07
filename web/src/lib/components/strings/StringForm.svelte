<script lang="ts">
	import { untrack } from "svelte";
	import type { Did } from "@atcute/lexicons/syntax";
	import { now as tidNow } from "@atcute/tid";
	import Button from "#lib/components/ui/Button.svelte";
	import Card from "#lib/components/ui/Card.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Spinner from "#lib/components/ui/Spinner.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Separator from "#lib/components/ui/Separator.svelte";
	import ArrowUp from "$icon/arrow-up";
	import Check from "$icon/check";
	import X from "$icon/x";
	import { getAuth } from "#lib/auth.svelte.ts";
	import AccountSelector from "#lib/components/auth/AccountSelector.svelte";
	import { contentStats } from "#lib/api/blob.ts";
	import { createBobbinClient } from "#lib/api/client.ts";
	import { putString, uploadStringContents } from "#lib/api/strings.ts";
	import type { StringRecord } from "#lib/api/records.ts";
	import { createAction } from "#lib/action.svelte.ts";
	import Field from "#lib/components/ui/Field.svelte";
	import PierreEditor from "#lib/components/editor/PierreEditor.svelte";
	import { plural } from "#lib/format.ts";

	interface Props {
		mode?: "create" | "edit";
		rkey?: string;
		swapRecord?: string;
		createdAt?: string;
		filename?: string;
		description?: string;
		content?: string;
		bobbinUrl: string;
		onsaved: (rkey: string, handle: string) => void;
		oncancel?: () => void;
	}

	let {
		mode = "create",
		rkey,
		swapRecord,
		createdAt,
		filename: initialFilename = "",
		description: initialDescription = "",
		content: initialContent = "",
		bobbinUrl,
		onsaved,
		oncancel
	}: Props = $props();

	const auth = getAuth();
	const accounts = $derived(auth?.accounts ?? []);

	let picked = $state<string | null>(null);
	const acting = $derived(
		accounts.find((account) => account.did === picked) ?? {
			did: auth?.currentDid ?? "",
			handle: auth?.currentUser?.handle ?? ""
		}
	);

	let filename = $state(untrack(() => initialFilename));
	let description = $state(untrack(() => initialDescription));
	let content = $state(untrack(() => initialContent));
	let lastCid = $state<string | undefined>(untrack(() => swapRecord));
	let lastRkey = $state<string | undefined>(untrack(() => rkey));

	const stats = $derived(contentStats(content));

	const publish = createAction(async (event: SubmitEvent) => {
		event.preventDefault();
		if (!auth?.currentDid) return;
		if (filename.trim() === "") throw new Error("Filename is required");
		if (content.length === 0) throw new Error("Content is required");
		const agent = await auth.agentFor(acting.did as Did);
		const targetRkey = lastRkey ?? tidNow();
		const record: StringRecord = {
			$type: "org.tangled.snippet.string",
			snippet: {
				$type: "org.tangled.snippet.string#textFile",
				name: filename.trim(),
				content: await uploadStringContents(agent, content)
			},
			description: description.trim(),
			createdAt: createdAt ?? new Date().toISOString()
		};
		const written = await putString(
			agent,
			createBobbinClient({ serviceUrl: bobbinUrl }),
			targetRkey,
			record,
			lastCid
		);
		lastRkey = targetRkey;
		lastCid = written.cid;
		onsaved(targetRkey, acting.handle);
	});
</script>

<Card>
	<form onsubmit={publish.run} class="flex flex-col gap-md">
		<div class="flex flex-col gap-sm">
			<div class="flex flex-col gap-xs md:flex-row">
				<Field label="Filename" required={true}>
					<Input
						id="filename"
						name="filename"
						placeholder="main.rs"
						required
						bind:value={filename}
						disabled={publish.loading}
						class="md:max-w-64"
					/>
				</Field>
				<Field label="Description" class="flex-1">
					<Input
						id="description"
						name="description"
						placeholder="What this string is for"
						maxlength={256}
						bind:value={description}
						disabled={publish.loading}
					/>
				</Field>
			</div>

			<Field label="Content" required={true}>
				<PierreEditor
					bind:contents={content}
					name={filename.trim() || undefined}
					disabled={publish.loading}
				/>
			</Field>
		</div>

		<div class="flex items-center justify-between">
			<div class="px-xs text-foreground-muted">
				<span class="typography-monospace-small"
					>{stats.lines} {plural(stats.lines, "line", "lines")}</span
				>
				<Separator variant="dot" class="px-2xs" />
				<span
					data-testid="contentBytes"
					data-bytes={stats.bytes}
					class="typography-monospace-small"
					>{stats.bytes} {plural(stats.bytes, "byte", "bytes")}</span
				>
			</div>

			<div class="flex items-center gap-xs">
				{#if mode === "edit"}
					<Button
						type="button"
						variant="default"
						icon={X}
						disabled={publish.loading}
						onclick={oncancel}
					>
						Cancel
					</Button>
				{/if}
				{#if mode === "create"}
					<AccountSelector
						{accounts}
						align="right"
						bind:value={() => acting.did, (did) => (picked = did)}
						label="Publish as"
						disabled={publish.loading}
						group="string-form"
					/>
				{/if}
				<Button
					type="submit"
					variant="primary"
					icon={publish.loading ? Spinner : mode === "edit" ? Check : ArrowUp}
					disabled={publish.loading}
				>
					{mode === "edit" ? "Save changes" : "Publish"}
				</Button>
			</div>
		</div>

		{#if publish.error}
			<ErrorAlert label={publish.error} />
		{/if}
	</form>
</Card>
