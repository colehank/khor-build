import assert from "node:assert/strict";
import { pollQueue } from "../src/lib/poll-queue.ts";

const poll = pollQueue();
const calls = [];
let finish;
const started = new Promise((resolve) => {
  poll(() => new Promise((done) => {
    calls.push("first");
    finish = done;
    resolve();
  }), true);
});
await started;

poll(async () => { calls.push("obsolete wake"); }, true);
poll(async () => { calls.push("regular beat"); });
const followed = new Promise((resolve) => {
  poll(async () => {
    calls.push("latest wake");
    resolve();
  }, true);
});
assert.deepEqual(calls, ["first"]);
finish();
await followed;
assert.deepEqual(calls, ["first", "latest wake"]);

const rejectable = new Promise((resolve) => {
  poll(async () => {
    calls.push("failed read");
    resolve();
    throw new Error("transient error");
  }, true);
});
await rejectable;
const recovered = new Promise((resolve) => {
  poll(async () => {
    calls.push("recovered");
    resolve();
  }, true);
});
await recovered;
assert.deepEqual(calls, ["first", "latest wake", "failed read", "recovered"]);
console.log("background poll queue: one active read, one latest follow-up and recovery after failure");
