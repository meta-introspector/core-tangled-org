import { afterEach, describe, expect, it, vi } from "vitest";
import { OBSTACLES, PLAYER, type ObstacleKind } from "./sprites";
import {
	SheepEngine,
	TUNING,
	VIEW,
	obstacleBox,
	playerBox,
	type GameState,
	type ObstacleState
} from "./engine";

function mulberry32(seed: number): () => number {
	let a = seed >>> 0;
	return () => {
		a = (a + 0x6d2b79f5) >>> 0;
		let t = Math.imul(a ^ (a >>> 15), 1 | a);
		t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
		return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
	};
}

const V = -TUNING.jumpVelocity;
const AIR_TIME = (2 * V) / TUNING.gravity;

function timeToRise(height: number): number {
	return (V - Math.sqrt(V * V - 2 * TUNING.gravity * height)) / TUNING.gravity;
}

function timeToFall(height: number): number {
	return (V + Math.sqrt(V * V - 2 * TUNING.gravity * height)) / TUNING.gravity;
}

function clearHeight(kind: ObstacleKind): number {
	const def = OBSTACLES[kind];
	return def.h - def.inset + 1;
}

const PLAYER_BOX_W = PLAYER.w - PLAYER.inset.left - PLAYER.inset.right;

function boxWidth(kind: ObstacleKind): number {
	const def = OBSTACLES[kind];
	return def.w - 2 * def.inset;
}

function earliestJump(kind: ObstacleKind, speed: number): number {
	return speed * timeToRise(clearHeight(kind));
}

function latestJump(kind: ObstacleKind, speed: number): number {
	return speed * timeToFall(clearHeight(kind)) - boxWidth(kind) - PLAYER_BOX_W;
}

function shouldJump(state: GameState): boolean {
	const player = playerBox(state.player);
	for (const obstacle of state.obstacles) {
		const box = obstacleBox(obstacle);
		if (box.left <= player.right) continue;
		const min = earliestJump(obstacle.kind, state.speed);
		const max = latestJump(obstacle.kind, state.speed);
		return box.left - player.right <= (min + max) / 2;
	}
	return false;
}

function passed(kind: ObstacleKind): ObstacleState {
	return { kind, x: TUNING.playerX - OBSTACLES[kind].w - 1, counted: false };
}

function running(rng: () => number = () => 0.5): SheepEngine {
	const engine = new SheepEngine({ rng });
	engine.start();
	return engine;
}

function jumpApex(engine: SheepEngine, releaseAfterMs = 0): number {
	engine.jumpPress();
	let apex = engine.state.player.y;
	for (let ms = 0; ms < 2000 && !engine.state.player.grounded; ms++) {
		engine.tick(1);
		if (releaseAfterMs > 0 && ms === releaseAfterMs) engine.jumpRelease();
		apex = Math.min(apex, engine.state.player.y);
	}
	return VIEW.ground - apex;
}

afterEach(() => {
	vi.useRealTimers();
});

describe("phases", () => {
	it("starts idle and ignores ticks until started", () => {
		const engine = new SheepEngine({ rng: () => 0.5 });
		engine.tick(100);
		engine.tick(100);
		expect(engine.state.phase).toBe("idle");
		expect(engine.state.groundOffset).toBe(0);
		expect(engine.state.obstacles).toHaveLength(0);
	});

	it("runs after start and the first press only starts the game", () => {
		const engine = new SheepEngine({ rng: () => 0.5 });
		engine.jumpPress();
		expect(engine.state.phase).toBe("running");
		expect(engine.state.player.grounded).toBe(true);
		engine.jumpPress();
		expect(engine.state.player.grounded).toBe(false);
	});

	it("only restarts from dead once the lockout has elapsed", () => {
		vi.useFakeTimers();
		vi.setSystemTime(0);
		const engine = running();
		engine.state.obstacles.push({ kind: "standing", x: TUNING.playerX, counted: false });
		engine.tick(16);
		expect(engine.state.phase).toBe("dead");

		vi.setSystemTime(TUNING.restartLockoutMs - 1);
		engine.start();
		expect(engine.state.phase).toBe("dead");

		vi.setSystemTime(TUNING.restartLockoutMs + 1);
		engine.start();
		expect(engine.state.phase).toBe("running");
		expect(engine.state.score).toBe(0);
		expect(engine.state.obstacles).toHaveLength(0);
	});

	it("ignores ticks while dead", () => {
		const engine = running();
		engine.state.obstacles.push({ kind: "standing", x: TUNING.playerX, counted: false });
		engine.tick(16);
		const offset = engine.state.groundOffset;
		engine.tick(100);
		expect(engine.state.phase).toBe("dead");
		expect(engine.state.groundOffset).toBe(offset);
	});

	it("reset restores a fresh state", () => {
		const engine = running(mulberry32(7));
		for (let i = 0; i < 100; i++) engine.tick(16);
		engine.jumpPress();
		engine.tick(16);
		engine.state.obstacles.push(passed("pair"));
		engine.tick(16);
		expect(engine.state.score).toBe(2);

		engine.reset();
		const s = engine.state;
		expect(s.phase).toBe("idle");
		expect(s.score).toBe(0);
		expect(s.night).toBe(false);
		expect(s.speed).toBe(TUNING.baseSpeed);
		expect(s.obstacles).toHaveLength(0);
		expect(s.groundOffset).toBe(0);
		expect(s.player).toEqual({ y: VIEW.ground, vy: 0, frame: 0, grounded: true });
		expect(s.clouds).toHaveLength(TUNING.cloudCount);
		expect(s.stars).toHaveLength(TUNING.starCount);
	});
});

describe("physics", () => {
	it("returns exactly to the ground and re-grounds after a jump", () => {
		const engine = running();
		const apex = jumpApex(engine);
		expect(engine.state.player.grounded).toBe(true);
		expect(engine.state.player.y).toBe(VIEW.ground);
		expect(engine.state.player.vy).toBe(0);
		expect(apex).toBeGreaterThan(115);
		expect(apex).toBeLessThan(125);
	});

	it("stays airborne for roughly the analytic air time", () => {
		const engine = running();
		engine.jumpPress();
		let ms = 0;
		while (!engine.state.player.grounded && ms < 2000) {
			engine.tick(1);
			ms++;
		}
		expect(ms).toBeGreaterThan(AIR_TIME * 1000 - 20);
		expect(ms).toBeLessThan(AIR_TIME * 1000 + 20);
	});

	it("short hop lowers the apex", () => {
		const full = jumpApex(running());
		const short = jumpApex(running(), 40);
		expect(short).toBeLessThan(full * 0.75);
		expect(short).toBeGreaterThan(0);
	});

	it("ignores a release while grounded or descending", () => {
		const engine = running();
		engine.jumpRelease();
		expect(engine.state.player.vy).toBe(0);
		engine.jumpPress();
		for (let i = 0; i < 400; i++) engine.tick(1);
		const descending = engine.state.player.vy;
		expect(descending).toBeGreaterThan(0);
		engine.jumpRelease();
		expect(engine.state.player.vy).toBe(descending);
	});

	it("clamps dt to the tick cap", () => {
		const engine = running();
		engine.jumpPress();
		engine.tick(5000);
		const dt = TUNING.maxDtMs / 1000;
		const vy = TUNING.jumpVelocity + TUNING.gravity * dt;
		expect(engine.state.player.vy).toBeCloseTo(vy, 6);
		expect(engine.state.player.y).toBeCloseTo(VIEW.ground + vy * dt, 6);
		expect(engine.state.player.grounded).toBe(false);
	});

	it("toggles the run frame while grounded", () => {
		const engine = running();
		expect(engine.state.player.frame).toBe(0);
		engine.tick(60);
		engine.tick(59);
		expect(engine.state.player.frame).toBe(0);
		engine.tick(2);
		expect(engine.state.player.frame).toBe(1);
		engine.tick(60);
		engine.tick(60);
		expect(engine.state.player.frame).toBe(0);
	});

	it("ramps speed with score up to the cap", () => {
		const engine = running();
		engine.tick(16);
		expect(engine.state.speed).toBe(TUNING.baseSpeed);
		engine.state.score = 10;
		engine.tick(16);
		expect(engine.state.speed).toBe(TUNING.baseSpeed + 60);
		engine.state.score = 1000;
		engine.tick(16);
		expect(engine.state.speed).toBe(TUNING.maxSpeed);
	});
});

describe("collision", () => {
	it("dies on overlap and reports the score once", () => {
		const engine = running();
		const overs: number[] = [];
		engine.onGameOver = (score) => overs.push(score);
		engine.state.obstacles.push(passed("standing"));
		engine.tick(1);
		expect(engine.state.score).toBe(1);
		engine.state.obstacles.push({ kind: "standing", x: TUNING.playerX, counted: false });
		engine.tick(1);
		engine.tick(1);
		engine.tick(1);
		expect(engine.state.phase).toBe("dead");
		expect(overs).toEqual([1]);
	});

	it("lets a horizontal graze through thanks to the insets", () => {
		const engine = running();
		const raw = TUNING.playerX + PLAYER.w - 3;
		engine.state.obstacles.push({ kind: "standing", x: raw, counted: false });
		expect(raw).toBeLessThan(TUNING.playerX + PLAYER.w);
		engine.tick(1);
		expect(engine.state.phase).toBe("running");
	});

	it("lets a vertical graze through thanks to the insets", () => {
		const engine = running();
		const def = OBSTACLES.standing;
		engine.state.obstacles.push({ kind: "standing", x: TUNING.playerX, counted: false });
		engine.state.player.y = VIEW.ground - def.h + def.inset - 1;
		engine.state.player.grounded = false;
		engine.state.player.vy = 0;
		expect(engine.state.player.y).toBeGreaterThan(VIEW.ground - def.h);
		engine.tick(1);
		expect(engine.state.phase).toBe("running");
	});

	it("dies when the same box actually overlaps after the insets", () => {
		const engine = running();
		const def = OBSTACLES.standing;
		engine.state.obstacles.push({ kind: "standing", x: TUNING.playerX, counted: false });
		engine.state.player.y = VIEW.ground - def.h + def.inset + 1;
		engine.state.player.grounded = false;
		engine.state.player.vy = 0;
		engine.tick(1);
		expect(engine.state.phase).toBe("dead");
	});
});

describe("scoring", () => {
	it("awards the sheep count of each kind", () => {
		const cases: [ObstacleKind, number][] = [
			["standing", 1],
			["sleeping", 1],
			["pair", 2],
			["stack", 2]
		];
		for (const [kind, count] of cases) {
			const engine = running();
			const scores: number[] = [];
			engine.onScore = (score) => scores.push(score);
			engine.state.obstacles.push(passed(kind));
			engine.tick(1);
			engine.tick(1);
			expect(scores).toEqual([count]);
			expect(engine.state.score).toBe(count);
		}
	});

	it("fires a milestone every 10 and flips night every 25", () => {
		const engine = running();
		const milestones: number[] = [];
		const flips: boolean[] = [];
		engine.onMilestone = (score) => milestones.push(score);
		engine.onNightFlip = (night) => flips.push(night);
		for (let i = 0; i < 50; i++) {
			engine.state.obstacles.push(passed("standing"));
			engine.tick(1);
		}
		expect(engine.state.score).toBe(50);
		expect(milestones).toEqual([10, 20, 30, 40, 50]);
		expect(flips).toEqual([true, false]);
		expect(engine.state.night).toBe(false);
	});

	it("crosses a milestone that a two-sheep obstacle skips over", () => {
		const engine = running();
		const milestones: number[] = [];
		engine.onMilestone = (score) => milestones.push(score);
		for (let i = 0; i < 9; i++) {
			engine.state.obstacles.push(passed("standing"));
			engine.tick(1);
		}
		expect(milestones).toEqual([]);
		engine.state.obstacles.push(passed("pair"));
		engine.tick(1);
		expect(engine.state.score).toBe(11);
		expect(milestones).toEqual([11]);
	});
});

describe("spawner", () => {
	it("keeps stacks out until the score threshold", () => {
		const engine = running(mulberry32(3));
		const seen = new Set<ObstacleKind>();
		for (let i = 0; i < 12000; i++) {
			for (const obstacle of engine.state.obstacles) seen.add(obstacle.kind);
			engine.state.obstacles.length = 0;
			engine.state.score = TUNING.stackMinScore - 1;
			engine.tick(16);
		}
		expect(seen).toEqual(new Set<ObstacleKind>(["standing", "sleeping", "pair"]));
	});

	it("spawns every kind once stacks are unlocked", () => {
		const engine = running(mulberry32(11));
		engine.state.score = TUNING.stackMinScore;
		const seen = new Set<ObstacleKind>();
		for (let i = 0; i < 12000; i++) {
			for (const obstacle of engine.state.obstacles) seen.add(obstacle.kind);
			engine.state.obstacles.length = 0;
			engine.state.score = TUNING.stackMinScore;
			engine.tick(16);
		}
		expect(seen).toEqual(new Set<ObstacleKind>(["standing", "sleeping", "pair", "stack"]));
	});

	it("leaves every minimum gap clearable at both ends of the speed ramp", () => {
		const kinds = Object.keys(OBSTACLES) as ObstacleKind[];
		for (const speed of [TUNING.baseSpeed, TUNING.maxSpeed]) {
			const gap = TUNING.spawnGapBase + speed * TUNING.spawnGapSpeedFactor;
			for (const first of kinds) {
				const min = earliestJump(first, speed);
				const max = latestJump(first, speed);
				expect(max).toBeGreaterThan(min);
				for (const second of kinds) {
					const landing = speed * AIR_TIME - min;
					expect(landing).toBeLessThan(gap - earliestJump(second, speed));
				}
			}
		}
	});

	it("never kills a perfect jumper over 200 obstacles up to cap speed", () => {
		const engine = running(mulberry32(1337));
		let cleared = 0;
		engine.onScore = () => {
			cleared++;
		};
		for (let i = 0; i < 40000 && engine.state.phase === "running" && cleared < 220; i++) {
			if (engine.state.player.grounded && shouldJump(engine.state)) engine.jumpPress();
			engine.tick(16);
		}
		expect(engine.state.phase).toBe("running");
		expect(cleared).toBeGreaterThanOrEqual(200);
		expect(engine.state.speed).toBe(TUNING.maxSpeed);
	});

	it("survives the tightest gaps a minimal rng can produce", () => {
		const engine = running(() => 0);
		let cleared = 0;
		engine.onScore = () => {
			cleared++;
		};
		for (let i = 0; i < 40000 && engine.state.phase === "running" && cleared < 220; i++) {
			if (engine.state.player.grounded && shouldJump(engine.state)) engine.jumpPress();
			engine.tick(16);
		}
		expect(engine.state.phase).toBe("running");
		expect(cleared).toBeGreaterThanOrEqual(200);
	});

	it("drops obstacles once they leave the field", () => {
		const engine = running(mulberry32(5));
		for (let i = 0; i < 3000; i++) {
			engine.state.player.y = VIEW.ground - 200;
			engine.state.player.grounded = false;
			engine.state.player.vy = 0;
			engine.tick(16);
		}
		expect(engine.state.phase).toBe("running");
		expect(engine.state.obstacles.length).toBeLessThan(6);
		for (const obstacle of engine.state.obstacles) {
			expect(obstacle.x + OBSTACLES[obstacle.kind].w).toBeGreaterThanOrEqual(0);
		}
	});
});

describe("scenery", () => {
	it("drifts clouds and stars slower than the ground and wraps them", () => {
		const engine = running(mulberry32(9));
		const cloud = { ...engine.state.clouds[0] };
		const star = { ...engine.state.stars[0] };
		engine.tick(100);
		const dx = engine.state.speed * 0.1;
		expect(engine.state.groundOffset).toBeCloseTo(dx % TUNING.groundTile, 6);
		expect(cloud.x - engine.state.clouds[0].x).toBeCloseTo(dx * TUNING.cloudSpeedFactor, 6);
		expect(star.x - engine.state.stars[0].x).toBeCloseTo(dx * TUNING.starSpeedFactor, 6);

		for (let i = 0; i < 4000; i++) engine.tick(16);
		for (const c of engine.state.clouds) expect(c.x).toBeGreaterThan(-40);
		for (const s of engine.state.stars) expect(s.x).toBeGreaterThan(-10);
	});
});
