<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, userEvent, waitFor, within } from "storybook/test";
	import ChevronDown from "$icon/chevron-down";
	import Pencil from "$icon/pencil";
	import Settings from "$icon/settings";
	import LogOut from "$icon/log-out";
	import Dropdown from "#lib/components/ui/Dropdown.svelte";
	import DropdownItem from "#lib/components/ui/DropdownItem.svelte";
	import DropdownSubmenu from "#lib/components/ui/DropdownSubmenu.svelte";
	import Info from "$icon/info";
	import DropdownGroup from "#lib/components/ui/DropdownGroup.svelte";

	const { Story } = defineMeta({
		title: "UI/Dropdown",
		component: Dropdown,
		tags: ["autodocs"]
	});
</script>

<!-- Click the trigger in the canvas to open the menu —
	`open` is internal state, not a prop. -->

{#snippet menuTrigger()}
	<span>Menu</span>
	<ChevronDown class="size-4" />
{/snippet}

{#snippet actionsTrigger()}
	<span>Actions</span>
	<ChevronDown class="size-4" />
{/snippet}

{#snippet firstTrigger()}
	<span>First</span>
	<ChevronDown class="size-4" />
{/snippet}

{#snippet secondTrigger()}
	<span>Second</span>
	<ChevronDown class="size-4" />
{/snippet}

<Story name="Plain trigger" asChild>
	<Dropdown trigger={menuTrigger} label="Menu">
		<DropdownItem icon={Pencil}>Edit</DropdownItem>
		<DropdownItem icon={Settings}>Settings</DropdownItem>
		<DropdownItem icon={LogOut} danger>Sign out</DropdownItem>
	</Dropdown>
</Story>

<Story name="Button trigger" asChild>
	<Dropdown variant="button" trigger={actionsTrigger} label="Actions">
		<DropdownItem icon={Pencil}>Edit</DropdownItem>
		<DropdownItem icon={Settings}>Settings</DropdownItem>
	</Dropdown>
</Story>

<!-- `size` goes straight to the trigger Button, so it drives the trigger's height,
	padding and label size the same way it does on a standalone Button. -->
<Story name="Button trigger sizes" asChild>
	<div class="flex items-center gap-sm">
		<Dropdown variant="button" size="small" trigger={actionsTrigger} label="Actions">
			<DropdownItem icon={Pencil}>Edit</DropdownItem>
			<DropdownItem icon={Settings}>Settings</DropdownItem>
		</Dropdown>
		<Dropdown variant="button" size="regular" trigger={actionsTrigger} label="Actions">
			<DropdownItem icon={Pencil}>Edit</DropdownItem>
			<DropdownItem icon={Settings}>Settings</DropdownItem>
		</Dropdown>
		<Dropdown variant="button" size="large" trigger={actionsTrigger} label="Actions">
			<DropdownItem icon={Pencil}>Edit</DropdownItem>
			<DropdownItem icon={Settings}>Settings</DropdownItem>
		</Dropdown>
	</div>
</Story>

<!-- `align="right"` anchors the menu's right edge to the trigger, for triggers near
	the right edge of the viewport (e.g. the topbar profile menu). Default is left. -->
<Story name="Right aligned" asChild>
	<div class="flex justify-end">
		<Dropdown align="right" trigger={menuTrigger} label="Menu">
			<DropdownItem icon={Pencil}>Edit</DropdownItem>
			<DropdownItem icon={Settings}>Settings</DropdownItem>
		</Dropdown>
	</div>
</Story>

<Story name="Item states" asChild>
	<Dropdown trigger={menuTrigger} label="Menu">
		<DropdownItem>Plain item</DropdownItem>
		<DropdownItem icon={Settings}>With icon</DropdownItem>
		<DropdownItem href="/">Link item</DropdownItem>
		<DropdownItem icon={LogOut} danger>Danger item</DropdownItem>
	</Dropdown>
</Story>

<!-- Dropdowns sharing a `group` close their siblings when one opens. -->
<Story name="Grouped" asChild>
	<div class="flex gap-sm">
		<Dropdown group="story-group" trigger={firstTrigger} label="First">
			<DropdownItem>One</DropdownItem>
			<DropdownItem>Two</DropdownItem>
		</Dropdown>
		<Dropdown group="story-group" trigger={secondTrigger} label="Second">
			<DropdownItem>Three</DropdownItem>
			<DropdownItem>Four</DropdownItem>
		</Dropdown>
	</div>
</Story>

<Story
	name="Submenu"
	asChild
	play={async ({ canvas }) => {
		const page = within(document.body);
		await userEvent.click(canvas.getByRole("button", { name: "Menu" }));
		const about = await page.findByRole("menuitem", { name: "About" });
		await waitFor(() => expect(page.getByRole("menuitem", { name: "Settings" })).toHaveFocus());
		const submenu = document.getElementById(about.getAttribute("aria-controls")!)!;
		await expect(submenu).toHaveAttribute("aria-labelledby", about.id);
		await expect(page.getByRole("group", { name: "Legal", hidden: true })).toBeInTheDocument();

		await userEvent.keyboard("{ArrowDown}{ArrowRight}");
		await waitFor(() => expect(submenu).toBeVisible());
		await expect(page.getByRole("menuitem", { name: "Blog" })).toHaveFocus();
		await userEvent.keyboard("{ArrowUp}");
		await expect(page.getByRole("menuitem", { name: "Privacy" })).toHaveFocus();
		await userEvent.keyboard("{ArrowLeft}");
		await expect(about).toHaveFocus();
		await expect(about).toHaveAttribute("aria-expanded", "false");

		await userEvent.keyboard("{Enter}");
		await expect(page.getByRole("menuitem", { name: "Blog" })).toHaveFocus();
		await userEvent.keyboard("{Escape}");
		await expect(about).toHaveFocus();
		await expect(document.getElementById("submenu-story")).toBeVisible();

		await userEvent.keyboard("{ArrowRight}");
		await userEvent.click(page.getByRole("menuitem", { name: "Docs" }));
		await waitFor(() => expect(submenu).not.toBeVisible());
		await expect(about).toHaveAttribute("aria-expanded", "false");
	}}
>
	<div class="flex justify-end">
		<Dropdown align="right" trigger={menuTrigger} label="Menu" id="submenu-story">
			<DropdownItem icon={Settings}>Settings</DropdownItem>
			<DropdownSubmenu label="About" icon={Info}>
				<DropdownGroup label="Resources">
					<DropdownItem>Blog</DropdownItem>
					<DropdownItem>Docs</DropdownItem>
				</DropdownGroup>
				<DropdownGroup label="Legal">
					<DropdownItem>Terms</DropdownItem>
					<DropdownItem>Privacy</DropdownItem>
				</DropdownGroup>
			</DropdownSubmenu>
			<DropdownItem icon={LogOut} danger>Sign out</DropdownItem>
		</Dropdown>
	</div>
</Story>
