<script lang="ts">
	import repoReadmeRenderedSanitizedHtml from "$lib/bones/repo-readme--rendered-sanitized-html.bones.json";
	import Bones from "$lib/components/ui/Bones.svelte";
</script>

<Bones class="mt-md" capture={repoReadmeRenderedSanitizedHtml} />
