<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import type { PlayContext } from "#storybook/play.ts";
	import type { ComponentProps } from "svelte";
	import { expect, fn, userEvent, waitFor } from "storybook/test";
	import TicketQueryInput from "#lib/components/repo/tickets/TicketQueryInput.svelte";

	const LABELS = ["bug", "good first issue", "docs"];
	const submitted = fn();
	const cleared = fn();

	const field = (canvas: PlayContext["canvas"]) =>
		canvas.getByRole("combobox", { name: "Search issues" }) as HTMLInputElement;

	const mirror = (canvasElement: HTMLElement) => {
		const node = canvasElement.querySelector<HTMLElement>("[data-query-mirror]");
		if (!node) throw new Error("no mirror");
		return node;
	};

	const segments = (canvasElement: HTMLElement, kind: string) =>
		[...mirror(canvasElement).querySelectorAll<HTMLElement>(`[data-segment="${kind}"]`)].map(
			(node) => node.textContent
		);

	const options = (canvas: PlayContext["canvas"]) =>
		canvas
			.queryAllByRole("option")
			.map((node) => node.querySelector("span")?.textContent?.trim());

	/** checks that the mirror text is the same as the input value */
	const expectAligned = async (canvas: PlayContext["canvas"], canvasElement: HTMLElement) =>
		expect(mirror(canvasElement).textContent).toBe(field(canvas).value);

	const highlights = async ({
		canvas,
		canvasElement
	}: PlayContext<"canvas" | "canvasElement">) => {
		await expectAligned(canvas, canvasElement);
		await expect(segments(canvasElement, "key")).toEqual(["is:", "label:", "is:"]);
		await expect(segments(canvasElement, "value")).toEqual(["closed", `"good first issue"`]);
		await expect(segments(canvasElement, "negation")).toEqual(["-"]);
		await expect(segments(canvasElement, "phrase")).toEqual([`"sea urchin"`]);
		await expect(segments(canvasElement, "text")).toEqual(["kelp", "foo:bar"]);
		const [invalid] = mirror(canvasElement).querySelectorAll<HTMLElement>(
			'[data-segment="invalid"]'
		);
		await expect(invalid.textContent).toBe("nope");
		await expect(invalid.title).toMatch(/is:nope/);
		await expect(field(canvas).dataset.problems).toBe("1");
	};

	const followsTyping = async ({
		canvas,
		canvasElement
	}: PlayContext<"canvas" | "canvasElement">) => {
		const input = field(canvas);
		await userEvent.type(input, "crash -label:docs ");
		await expectAligned(canvas, canvasElement);
		await expect(segments(canvasElement, "key")).toEqual(["label:"]);
		await expect(segments(canvasElement, "negation")).toEqual(["-"]);
		await userEvent.type(input, "is:open,");
		await expect(segments(canvasElement, "invalid")).toEqual(["is:"]);
		await userEvent.type(input, "closed");
		await expect(segments(canvasElement, "invalid")).toEqual([]);
		await expect(segments(canvasElement, "comma")).toEqual([","]);
		await expectAligned(canvas, canvasElement);
	};

	const completesKeysThenValues = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.type(input, "la");
		await expect(options(canvas)).toEqual(["label:"]);
		await expect(input).toHaveAttribute("aria-expanded", "true");
		await userEvent.keyboard("{Tab}");
		await expect(input.value).toBe("label:");
		await expect(document.activeElement).toBe(input);
		await waitFor(() => expect(options(canvas)).toEqual(LABELS));
		await userEvent.keyboard("{ArrowDown}{ArrowDown}");
		await expect(input).toHaveAttribute(
			"aria-activedescendant",
			canvas.getAllByRole("option")[1].id
		);
		await expect(canvas.getAllByRole("option")[1]).toHaveAttribute("aria-selected", "true");
		await userEvent.keyboard("{Enter}");
		await expect(input.value).toBe(`label:"good first issue" `);
		await expect(input.selectionStart).toBe(input.value.length);
		await expect(submitted).not.toHaveBeenCalled();
	};

	const completesListValues = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.type(input, "label:bug,");
		await expect(options(canvas)).toEqual(["good first issue", "docs"]);
		await userEvent.type(input, "d");
		await expect(options(canvas)).toEqual(["docs"]);
		await userEvent.keyboard("{Tab}");
		await expect(input.value).toBe("label:bug,docs ");
	};

	const offersStatesAndPicksByMouse = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.type(input, "kelp is:");
		await expect(options(canvas)).toEqual(["open", "completed", "closed"]);
		await userEvent.click(canvas.getByRole("option", { name: /closed/ }));
		await expect(input.value).toBe("kelp is:closed ");
		await expect(document.activeElement).toBe(input);
	};

	const enterSearchesUnlessYouPicked = async ({ canvas }: PlayContext) => {
		submitted.mockClear();
		const input = field(canvas);
		await userEvent.type(input, "kelp is:");
		await expect(canvas.queryAllByRole("option").length).toBeGreaterThan(0);
		await userEvent.keyboard("{Enter}");
		await expect(submitted).toHaveBeenCalledTimes(1);
		await expect(submitted).toHaveBeenLastCalledWith("kelp is:");
	};

	const escapeDismisses = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.type(input, "is:");
		await expect(canvas.queryByRole("listbox")).not.toBeNull();
		await userEvent.keyboard("{Escape}");
		await expect(canvas.queryByRole("listbox")).toBeNull();
		await expect(input).toHaveAttribute("aria-expanded", "false");
		await userEvent.type(input, "o");
		await expect(options(canvas)).toEqual(["open"]);
	};

	const closesOnBlur = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.type(input, "is:");
		await expect(canvas.queryByRole("listbox")).not.toBeNull();
		await userEvent.click(canvas.getByText("outside"));
		await expect(canvas.queryByRole("listbox")).toBeNull();
	};

	const quietInsidePhrases = async ({ canvas }: PlayContext) => {
		await userEvent.type(field(canvas), `"is`);
		await expect(canvas.queryByRole("listbox")).toBeNull();
	};

	const clears = async ({ canvas, canvasElement }: PlayContext<"canvas" | "canvasElement">) => {
		cleared.mockClear();
		const input = field(canvas);
		await expect(input.value).toBe("is:open kelp");
		await userEvent.click(canvas.getByRole("button", { name: "Clear search" }));
		await expect(input.value).toBe("");
		await expect(cleared).toHaveBeenCalledTimes(1);
		await expect(document.activeElement).toBe(input);
		await expect(canvas.queryByRole("button", { name: "Clear search" })).toBeNull();
		await expectAligned(canvas, canvasElement);
	};

	const showsServerError = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		const message = canvas.getByText(/is not valid, expected/);
		await expect(message).toBeVisible();
		await expect(input).toHaveAttribute("aria-invalid", "true");
		await expect(input.getAttribute("aria-describedby")).toBe(message.id);
	};

	const scrollsWithTheCaret = async ({
		canvas,
		canvasElement
	}: PlayContext<"canvas" | "canvasElement">) => {
		const input = field(canvas);
		await userEvent.click(input);
		await userEvent.keyboard("{End}");
		await userEvent.type(input, " label:docs");
		await waitFor(() => expect(input.scrollLeft).toBeGreaterThan(0));
		const inner = mirror(canvasElement).firstElementChild as HTMLElement;
		await waitFor(() =>
			expect(inner.style.transform).toBe(`translateX(${-input.scrollLeft}px)`)
		);
	};

	const keepsItsSize = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		const box = input.closest("div.relative.pr-8") as HTMLElement;
		const size = () => {
			const { width, height } = box.getBoundingClientRect();
			return { width, height, text: input.getBoundingClientRect().width };
		};
		const empty = size();
		await userEvent.type(input, "k");
		await expect(canvas.getByRole("button", { name: "Clear search" })).toBeVisible();
		await expect(size()).toEqual(empty);
		await userEvent.click(canvas.getByRole("button", { name: "Clear search" }));
		await expect(size()).toEqual(empty);
	};

	const clickLandsAfterTheQuery = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.pointer({ keys: "[MouseLeft]", target: input, offset: 0 });
		await waitFor(() => expect(input.value).toBe("is:open "));
		await waitFor(() => expect(input.selectionStart).toBe(8));
		await expect(input.selectionEnd).toBe(8);
		await userEvent.keyboard("kelp");
		await expect(input.value).toBe("is:open kelp");
		await userEvent.pointer({ keys: "[MouseLeft]", target: input, offset: 2 });
		await expect(input.selectionStart).toBe(2);
	};

	const tabLandsAfterTheQuery = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.tab();
		await expect(document.activeElement).toBe(input);
		await waitFor(() => expect(input.selectionStart).toBe(input.value.length));
		await expect(input.value).toBe("is:open ");
	};

	const tabLeavesAnEmptyToken = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.tab();
		await waitFor(() => expect(canvas.queryByRole("listbox")).not.toBeNull());
		await userEvent.tab();
		await expect(document.activeElement).toBe(
			canvas.getByRole("button", { name: "Clear search" })
		);
		await expect(input.value).toBe("is:open ");
	};

	const spacedQueriesStayPut = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.click(input);
		await waitFor(() => expect(input.selectionStart).toBe(8));
		await expect(input.value).toBe("is:open ");
	};

	const clearsToTheDefault = async ({ canvas }: PlayContext) => {
		cleared.mockClear();
		const input = field(canvas);
		await userEvent.click(canvas.getByRole("button", { name: "Clear search" }));
		await expect(input.value).toBe("is:open ");
		await waitFor(() => expect(input.selectionStart).toBe(8));
		await expect(document.activeElement).toBe(input);
		await expect(cleared).toHaveBeenCalledTimes(1);
		await expect(canvas.queryByRole("listbox")).toBeNull();
		await expect(input).toHaveAttribute("aria-expanded", "false");
		await userEvent.keyboard("la");
		await expect(options(canvas)).toEqual(["label:"]);
	};

	const refocusOffersAgain = async ({ canvas }: PlayContext) => {
		const input = field(canvas);
		await userEvent.click(canvas.getByRole("button", { name: "Clear search" }));
		await expect(canvas.queryByRole("listbox")).toBeNull();
		await userEvent.click(canvas.getByText("outside"));
		await userEvent.click(input);
		await waitFor(() => expect(canvas.queryByRole("listbox")).not.toBeNull());
	};

	const { Story } = defineMeta({
		title: "Repo/Tickets/TicketQueryInput",
		component: TicketQueryInput,
		tags: ["autodocs"],
		args: {
			label: "Search issues",
			labels: LABELS,
			value: ""
		}
	});
</script>

{#snippet inForm(args: ComponentProps<typeof TicketQueryInput>)}
	<form
		class="max-w-96"
		onsubmit={(event) => {
			event.preventDefault();
			submitted(new FormData(event.currentTarget).get("q"));
		}}
	>
		<TicketQueryInput {...args} onclear={cleared} />
	</form>
	<p class="mt-xl">outside</p>
{/snippet}

<Story name="Empty" template={inForm} />

<Story
	name="Highlighted"
	args={{ value: `kelp -is:closed label:"good first issue" is:nope foo:bar "sea urchin"` }}
	template={inForm}
	play={highlights}
/>

<Story name="Follows typing" template={inForm} play={followsTyping} />

<Story name="Completes keys then values" template={inForm} play={completesKeysThenValues} />

<Story name="Completes list values" template={inForm} play={completesListValues} />

<Story name="Offers states, picked by mouse" template={inForm} play={offersStatesAndPicksByMouse} />

<Story name="Enter searches" template={inForm} play={enterSearchesUnlessYouPicked} />

<Story name="Escape dismisses" template={inForm} play={escapeDismisses} />

<Story name="Closes on blur" template={inForm} play={closesOnBlur} />

<Story name="Quiet inside phrases" template={inForm} play={quietInsidePhrases} />

<Story
	name="Click lands after the query"
	args={{ value: "is:open" }}
	template={inForm}
	play={clickLandsAfterTheQuery}
/>

<Story
	name="Tab lands after the query"
	args={{ value: "is:open" }}
	template={inForm}
	play={tabLandsAfterTheQuery}
/>

<Story
	name="Tab leaves an empty token"
	args={{ value: "is:open" }}
	template={inForm}
	play={tabLeavesAnEmptyToken}
/>

<Story
	name="Spaced queries stay put"
	args={{ value: "is:open " }}
	template={inForm}
	play={spacedQueriesStayPut}
/>

<Story
	name="Clears to the default"
	args={{ value: "is:closed label:bug kelp", resetTo: "is:open" }}
	template={inForm}
	play={clearsToTheDefault}
/>

<Story
	name="Refocus after clearing offers keys again"
	args={{ value: "kelp", resetTo: "is:open" }}
	template={inForm}
	play={refocusOffersAgain}
/>

<Story name="Keeps its size while typing" template={inForm} play={keepsItsSize} />

<Story name="Clears" args={{ value: "is:open kelp" }} template={inForm} play={clears} />

<Story
	name="Server error"
	args={{
		value: "is:nope",
		error: "`is:nope` is not valid, expected open, closed or merged"
	}}
	template={inForm}
	play={showsServerError}
/>

<Story
	name="Long query scrolls"
	args={{
		value: 'is:open label:"good first issue" label:bug -label:docs author:alice.tngl.sh kelp forest crash'
	}}
	template={inForm}
	play={scrollsWithTheCaret}
/>

<Story name="Pulls" args={{ label: "Search pull requests", isPull: true, value: "is:merged" }} />
