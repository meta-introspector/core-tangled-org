<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect, fn, userEvent, waitFor } from "storybook/test";
	import TicketSearch from "$lib/components/repo/tickets/TicketSearch.svelte";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas" | "canvasElement">;

	const startsFromTheQuery = async ({ canvas, canvasElement }: PlayContext) => {
		const input = canvas.getByRole("combobox", { name: "Search issues" }) as HTMLInputElement;
		await expect(input.value).toBe("is:closed label:bug");
		await expect(input.name).toBe("q");
		const form = canvasElement.querySelector("form");
		await expect(form).toHaveAttribute("method", "GET");
		await expect(form).toHaveAttribute("role", "search");
	};

	const errorFollowsTheSubmittedQuery = async ({ canvas }: PlayContext) => {
		const input = canvas.getByRole("combobox", { name: "Search issues" }) as HTMLInputElement;
		await expect(canvas.getByText(/is not valid/)).toBeVisible();
		await expect(input).toHaveAttribute("aria-invalid", "true");
		await userEvent.type(input, "n");
		await expect(canvas.queryByText(/is not valid/)).toBeNull();
		await expect(input).not.toHaveAttribute("aria-invalid");
		await userEvent.keyboard("{Backspace}");
		await expect(canvas.getByText(/is not valid/)).toBeVisible();
	};

	const navigated = fn(async () => {});

	const clearingGoesHome = async ({ canvas }: PlayContext) => {
		navigated.mockClear();
		const input = canvas.getByRole("combobox", { name: "Search issues" }) as HTMLInputElement;
		await userEvent.click(canvas.getByRole("button", { name: "Clear search" }));
		await waitFor(() => expect(navigated).toHaveBeenCalledTimes(1));
		await waitFor(() => expect(input.value).toBe("is:open "));
		await waitFor(() => expect(input.selectionStart).toBe(8));
		await expect(document.activeElement).toBe(input);
		const [to] = navigated.mock.calls[0] as unknown as [string];
		await expect(String(to)).not.toContain("?");
	};

	const listEscapesClippedParents = async ({ canvas, canvasElement }: PlayContext) => {
		const input = canvas.getByRole("combobox", { name: "Search issues" }) as HTMLInputElement;
		await userEvent.click(input);
		await userEvent.keyboard("{End} is:");
		const list = await canvas.findByRole("listbox");
		await expect(list.matches(":popover-open")).toBe(true);
		const clip = canvasElement.querySelector("[data-clip]")!.getBoundingClientRect();
		const panel = list.getBoundingClientRect();
		await expect(panel.bottom).toBeGreaterThan(clip.bottom);
		const field = input.closest("div.relative.pr-8")!.getBoundingClientRect();
		await expect(Math.round(panel.width)).toBe(Math.round(field.width));
		await expect(panel.top).toBeGreaterThanOrEqual(field.bottom);
		await expect(
			document.elementFromPoint(panel.left + 8, panel.bottom - 8)?.closest('[role="listbox"]')
		).toBe(list);
	};

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketSearch",
		component: TicketSearch,
		tags: ["autodocs"],
		args: {
			isPull: false,
			query: "is:open",
			labels: ["bug", "good first issue"]
		}
	});
</script>

<Story name="Issues">
	{#snippet template(args)}
		<div class="max-w-96"><TicketSearch {...args} /></div>
	{/snippet}
</Story>

<Story name="Pulls" args={{ isPull: true, query: "is:merged" }}>
	{#snippet template(args)}
		<div class="max-w-96"><TicketSearch {...args} /></div>
	{/snippet}
</Story>

<Story
	name="Starts from the query"
	args={{ query: "is:closed label:bug" }}
	play={startsFromTheQuery}
>
	{#snippet template(args)}
		<div class="max-w-96"><TicketSearch {...args} /></div>
	{/snippet}
</Story>

<Story
	name="Error follows the submitted query"
	args={{
		query: "is:nope",
		error: "`is:nope` is not valid, expected open, closed or merged"
	}}
	play={errorFollowsTheSubmittedQuery}
>
	{#snippet template(args)}
		<div class="max-w-96"><TicketSearch {...args} /></div>
	{/snippet}
</Story>

<Story
	name="Clearing goes back to open"
	args={{ query: "is:closed label:bug kelp" }}
	parameters={{ sveltekit_experimental: { navigation: { goto: navigated } } }}
	play={clearingGoesHome}
>
	{#snippet template(args)}
		<div class="max-w-96"><TicketSearch {...args} /></div>
	{/snippet}
</Story>

<Story name="List escapes clipped parents" play={listEscapesClippedParents}>
	{#snippet template(args)}
		<div data-clip class="h-12 max-w-96 overflow-hidden rounded-md p-1 edge-ring">
			<TicketSearch {...args} />
		</div>
	{/snippet}
</Story>
