import { test } from "node:test";
import assert from "node:assert/strict";
import { loginErrorMessage } from "./login.js";

test("wrong credentials say so", () => {
  assert.equal(loginErrorMessage(401), "Invalid username or password.");
});

// drift D1: the lockout used to read as a generic failure, inviting more tries
test("a locked-out login says to wait", () => {
  assert.equal(loginErrorMessage(429), "Too many failed sign-ins, try again in 15 minutes.");
});

test("anything else is a generic failure", () => {
  assert.equal(loginErrorMessage(500), "Login failed. Please try again.");
  assert.equal(loginErrorMessage(404), "Login failed. Please try again.");
});
