<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import SettingsHeader from "#lib/components/settings/SettingsHeader.svelte";
	import SettingsSection from "#lib/components/settings/SettingsSection.svelte";
	import SettingsBlock from "#lib/components/settings/SettingsBlock.svelte";
	import SettingsRow from "#lib/components/settings/SettingsRow.svelte";
	import CodeChip from "#lib/components/settings/CodeChip.svelte";
	import Button from "#lib/components/ui/Button.svelte";
	import Input from "#lib/components/ui/Input.svelte";
	import Toggle from "#lib/components/ui/Toggle.svelte";
</script>

<Skeleton loading>
	<div class="flex w-full flex-col gap-3xl">
		<SettingsHeader title="General" description="Configure repository behavior and defaults." />
		<SettingsSection title="Repository">
			<SettingsRow title="Default branch" stack>
				<Input value="main" class="w-full sm:w-80" />
			</SettingsRow>
			<SettingsRow title="Protected">
				<Toggle aria-label="Protected" />
			</SettingsRow>
			<SettingsRow title="Repository identifier" stack>
				<CodeChip>did:plc:repo</CodeChip>
			</SettingsRow>
		</SettingsSection>
		<SettingsBlock
			title="Danger zone"
			description="Changes here affect every collaborator."
			separator
		>
			{#snippet action()}
				<Button variant="danger">Delete repository</Button>
			{/snippet}
		</SettingsBlock>
	</div>
</Skeleton>
