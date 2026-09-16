<script lang="ts">
	import { goto } from "$app/navigation";
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import DrillDown from "$lib/components/settings/DrillDown.svelte";
	import MemberPicker from "$lib/components/organization/MemberPicker.svelte";
	import { organizationMembers } from "$lib/components/profile/organization/mock";

	const handle = $derived(decodeURIComponent(page.params.handle ?? ""));
	const backHref = $derived(`/${handle}/settings/members`);
	const excludeDids = organizationMembers.map((member) => member.did);
</script>

<DrillDown
	backLabel="Members"
	{backHref}
	title="Add members"
	description="Invite people to act on behalf of this organization."
>
	<MemberPicker {excludeDids} onInvite={() => void goto(resolve(backHref as "/"))} />
</DrillDown>
