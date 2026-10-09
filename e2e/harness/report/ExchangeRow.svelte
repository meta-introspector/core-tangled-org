<script lang="ts">
	import ChevronRight from "$icon/chevron-right";
	import type { Exchange } from "./data";

	let { exchange }: { exchange: Exchange } = $props();
	const status = $derived(exchange.status ?? 0);

	const pathOf = (url: string) => {
		const { pathname, search } = new URL(url);
		return pathname.startsWith("/xrpc/")
			? `${pathname.slice(6)}${search}`
			: `${pathname}${search}`;
	};
	// json quoted so html can't turn the \r in a body into a \n
	const rawAttr = (body: string) => {
		try {
			if (JSON.stringify(JSON.parse(body)) === body) return undefined;
		} catch {
			if (!/^\n|\r/.test(body)) return undefined;
		}
		return JSON.stringify(body);
	};
	const bytes = (text: string) => {
		const size = new TextEncoder().encode(text).length;
		return size < 1024 ? `${size} B` : `${(size / 1024).toFixed(1)} kB`;
	};
	const pretty = (body: string) => {
		try {
			return JSON.stringify(JSON.parse(body), null, 2);
		} catch {
			return body;
		}
	};
	const quote = (text: string) =>
		/^[\w@%+=:,./-]+$/.test(text)
			? text
			: `$'${text
					.replace(/[\\']/g, (char) => `\\${char}`)
					.replace(/\n/g, "\\n")
					.replace(/\r/g, "\\r")
					.replace(/\t/g, "\\t")}'`;
	// dev hosts resolve only in the browser, so curl pins the ip and skips the dev ca
	const curl = (exchange: Exchange) => {
		const local = new URL(exchange.url).hostname.endsWith(".tngl.boltless.dev");
		const headers = Object.entries(exchange.request?.headers ?? {}).filter(
			([name]) =>
				!name.startsWith(":") &&
				!["host", "content-length", "accept-encoding"].includes(name)
		);
		return [
			"curl -sS",
			...(local ? ["-k --connect-to ::127.0.0.1:"] : []),
			...(exchange.method === "GET" ? [] : [`-X ${exchange.method}`]),
			...headers.map(([name, value]) => `-H ${quote(`${name}: ${value}`)}`),
			...(exchange.request?.body ? [`--data-raw ${quote(exchange.request.body)}`] : []),
			quote(exchange.url)
		].join(" ");
	};
	const panel =
		"overflow-auto rounded-sm bg-background-default px-xs py-3xs typography-monospace-small";
</script>

<!-- the tree and raw view start hidden, so without js the pretty text is the view -->
{#snippet body(text: string)}
	<div data-body class="flex min-w-0 flex-col gap-3xs">
		<div class="flex min-h-6 flex-wrap items-center gap-3xs">
			<span class="mr-auto typography-paragraph-mini text-foreground-muted tabular-nums"
				>body · {bytes(text)}</span
			>
			<span data-body-tools></span>
		</div>
		<pre
			data-pretty
			data-raw={rawAttr(text)}
			class={[panel, "max-h-80 whitespace-pre"]}>{pretty(text)}</pre>
		<div data-tree hidden class={[panel, "max-h-96"]}></div>
		<pre data-raw-view hidden class={[panel, "max-h-80 break-all whitespace-pre-wrap"]}></pre>
	</div>
{/snippet}

{#snippet message(label: string, part: Exchange["request"])}
	{@const headers = Object.entries(part?.headers ?? {})}
	{#if headers.length || part?.body}
		<div class="flex min-w-0 flex-col gap-3xs">
			<span class="typography-paragraph-small text-foreground-muted">{label}</span>
			{#if headers.length}
				<pre class={[panel, "max-h-64 whitespace-pre"]}>{headers
						.map(([name, value]) => `${name}: ${value}`)
						.join("\n")}</pre>
			{/if}
			{#if part?.body}
				{@render body(part.body)}
			{/if}
		</div>
	{/if}
{/snippet}

<li class="min-w-0">
	<details class="group/request" data-request>
		<summary
			class="flex items-center gap-xs px-sm py-2xs typography-monospace-small hover:bg-foreground-default/5"
		>
			<ChevronRight
				class="size-3 shrink-0 text-foreground-muted transition-transform group-open/request:rotate-90"
				aria-hidden="true"
			/>
			<span class="w-10 shrink-0 text-foreground-muted">{exchange.method}</span>
			<span class="min-w-0 flex-1 truncate" title={exchange.url}>{pathOf(exchange.url)}</span>
			{#if exchange.by === "browser"}
				<span class="hidden shrink-0 text-foreground-subtle sm:inline">browser</span>
			{/if}
			<span
				class={[
					"shrink-0 tabular-nums",
					status >= 400 || !status
						? "text-foreground-danger-strong"
						: "text-foreground-success"
				]}>{exchange.status ?? exchange.error ?? "-"}</span
			>
			<span class="w-12 shrink-0 text-right text-foreground-muted tabular-nums"
				>{exchange.ms}ms</span
			>
		</summary>
		<div class="flex min-w-0 flex-col gap-xs border-t border-border-default px-sm py-xs">
			<div class="flex flex-wrap items-center gap-xs typography-paragraph-small">
				<span class="min-w-0 typography-monospace-small break-all">{exchange.url}</span>
				<button
					type="button"
					data-copy={curl(exchange)}
					hidden
					class="cursor-pointer text-foreground-muted underline hover:text-foreground-default"
					>copy as curl</button
				>
			</div>
			{@render message("request", exchange.request)}
			{@render message("response", exchange.response)}
		</div>
	</details>
</li>

<style>
	:global([data-tree] details[open] > summary > svg) {
		transform: rotate(90deg);
	}
	:global([data-tree] details[open] > summary > [data-preview]) {
		display: none;
	}
	:global([data-tree] .row) {
		display: flex;
		align-items: baseline;
		gap: 0.25rem;
		min-width: 0;
	}
	:global([data-tree] .row > svg) {
		align-self: center;
		transition: transform 0.1s;
	}
	/* the caret is 0.75rem wide, leaves match it so keys stay aligned */
	:global([data-tree] .leaf) {
		width: 0.75rem;
		flex-shrink: 0;
	}
	:global([data-tree] .kids) {
		margin-left: 0.35rem;
		padding-left: 0.75rem;
		border-left: 1px solid var(--color-border-subtle);
	}
	:global([data-tree] .key) {
		color: var(--color-syntax-function);
		flex-shrink: 0;
	}
	:global([data-tree] .key::after) {
		content: ":";
		color: var(--color-syntax-punctuation);
	}
	:global([data-tree] .str) {
		color: var(--color-syntax-string);
		white-space: pre-wrap;
		overflow-wrap: anywhere;
		min-width: 0;
	}
	:global([data-tree] .num),
	:global([data-tree] .bool) {
		color: var(--color-syntax-constant);
	}
	:global([data-tree] .nul),
	:global([data-tree] .punct) {
		color: var(--color-syntax-punctuation);
		white-space: nowrap;
		flex-shrink: 0;
	}
	:global([data-tree] [data-preview]) {
		flex: 1;
		color: var(--color-foreground-subtle);
		white-space: nowrap;
		overflow: hidden;
		text-overflow: ellipsis;
		min-width: 0;
	}
	:global([data-tree] .more) {
		margin-left: 0.5rem;
		color: var(--color-foreground-muted);
		text-decoration: underline;
		cursor: pointer;
		font-family: var(--font-sans);
	}
	:global([data-view][aria-pressed="true"]) {
		background: var(--color-background-inset);
		color: var(--color-foreground-default);
	}
	:global([data-view][aria-pressed="false"]) {
		color: var(--color-foreground-muted);
	}
</style>
