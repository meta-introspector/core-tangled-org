<script lang="ts" generics="T">
	import type { Snippet } from "svelte";
	import { Skeleton, type SkeletonProps } from "skullet/svelte";
	import SampleScope from "#lib/components/ui/SampleScope.svelte";

	type Props = Omit<SkeletonProps<T>, "sample" | "children"> & {
		sample?: NoInfer<T>;
		children?: Snippet<[NoInfer<T>]>;
	};

	let props: Props = $props();

	const pending = (value: unknown): value is PromiseLike<T> =>
		typeof (value as PromiseLike<T> | null)?.then === "function";

	let settled = $state.raw<{ from: unknown; value?: T; error?: unknown } | null>(null);
	let kept = $state.raw<{ id?: string; value: T } | null>(null);

	$effect(() => {
		const source = props.data;
		if (!pending(source)) return;
		source.then(
			(value) => {
				if (props.data !== source) return;
				settled = { from: source, value };
				kept = { id: props.id, value };
			},
			(error: unknown) => {
				if (props.data === source) settled = { from: source, error: error ?? true };
			}
		);
	});

	$effect(() => {
		const source = props.data;
		if (!pending(source) && source != null) kept = { id: props.id, value: source };
	});

	const ours = $derived(settled?.from === props.data ? settled : null);
	const data = $derived(
		pending(props.data)
			? ours && "value" in ours
				? ours.value
				: kept?.id === props.id
					? kept?.value
					: undefined
			: props.data
	);
	const error = $derived(props.error ?? ours?.error);
	const forwarded = $derived("data" in props ? { data, error } : { error });
	const loading = $derived(
		!!props.loading || ("data" in props && data == null && !error && !props.empty)
	);
</script>

{#snippet scoped(value: T)}
	<SampleScope sample={loading}>{@render props.children?.(value)}</SampleScope>
{/snippet}

{#snippet scopedSkeleton()}
	<SampleScope sample>{@render props.skeleton?.()}</SampleScope>
{/snippet}

<Skeleton
	{...props}
	{...forwarded}
	children={props.children && scoped}
	skeleton={props.skeleton && scopedSkeleton}
/>
