import { getContext, setContext } from "svelte";

const SAMPLE = Symbol("sample");

export const setSample = (sample: boolean) => setContext(SAMPLE, sample);

export const isSample = () => getContext<boolean | undefined>(SAMPLE) ?? false;
