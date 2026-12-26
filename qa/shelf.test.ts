import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import { frameAt } from '../site/shelf.js';

const trace = JSON.parse(readFileSync(new URL('../site/data/trace.json', import.meta.url), 'utf8'));
const end = trace.frames.at(-1).ms;
const rounded = (fills: number[]) => fills.map((fill) => Number(fill.toFixed(4)));

test('começa vazio, passa pelos quadros medidos e termina com os oito cheios', () => {
    assert.deepEqual(frameAt(trace, 0), { status: 'connecting', clock: 0, fills: Array(8).fill(0) });
    for (const { ms, segments } of trace.frames) {
        const measured = segments.map(({ start, position, end: last }) => (position - start) / (last - start));
        assert.deepEqual(rounded(frameAt(trace, ms).fills), rounded(measured), `quadro de ${ms} ms`);
    }
    assert.equal(frameAt(trace, end - 1).status, 'downloading');
    for (const ms of [end, end + 1, Infinity]) {
        assert.equal(frameAt(trace, ms).status, 'completed');
        assert.deepEqual(frameAt(trace, ms).fills, Array(8).fill(1));
    }
});

test('entre dois quadros o trecho enche por igual', () => {
    const [before, after] = trace.frames;
    const middle = frameAt(trace, (before.ms + after.ms) / 2).fills[0];
    assert.equal(middle, (0.0625 + 0.125) / 2);
});

test('na queda só o quinto trecho para, e depois ele retoma de onde estava', () => {
    const plan = { drops: [1500] };
    const [dropped, later] = [frameAt(trace, 1600, plan), frameAt(trace, 3000, plan)];
    assert.equal(dropped.status, 'fallen');
    assert.equal(later.status, 'resuming');
    assert.equal(later.fills[4], dropped.fills[4]);
    assert.ok(later.fills[3] > dropped.fills[3]);
    assert.equal(frameAt(trace, end, plan).status, 'downloading');
    assert.equal(frameAt(trace, end + 2400, plan).status, 'completed');
});

test('arquivo trocado volta ao zero e termina', () => {
    const plan = { changedAt: 2000 };
    assert.ok(frameAt(trace, 1999, plan).fills[0] > 0.4);
    assert.deepEqual(frameAt(trace, 2000, plan), { status: 'restarted', clock: 0, fills: Array(8).fill(0) });
    assert.equal(frameAt(trace, 2000 + end, plan).status, 'completed');
});

test('servidor que entrega menos para com erro, sem encher', () => {
    const failed = frameAt(trace, Infinity, { failsAt: 3000 });
    assert.equal(failed.status, 'error');
    assert.ok(failed.fills.every((fill) => fill < 1));
});
