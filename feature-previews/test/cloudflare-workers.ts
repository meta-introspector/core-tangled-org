// vitest runs in node, where the workers runtime module doesn't exist
export class DurableObject<Env = unknown> {
  constructor(
    readonly ctx: unknown,
    readonly env: Env,
  ) {}
}
