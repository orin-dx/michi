// Rust/JS parity: every case in fixtures/parity-corpus.json is built here through the npm package, and in
// crates/michi-core/tests/parity_corpus.rs through the public Rust API. Both must render the recorded text, json and
// user bytes exactly, so a binding that converts a value, a default or a name differently from Rust fails one side.
import { describe, it } from 'node:test'
import assert from 'node:assert/strict'
import { readFileSync } from 'node:fs'
import { AgentResponse } from '../index.js'

const corpus = JSON.parse(readFileSync(new URL('./fixtures/parity-corpus.json', import.meta.url), 'utf8'))

const steps = {
  items: (r, s) => r.items(s.rows, s.fields, s.totalCount),
  kvItems: (r, s) => r.kvItems(s.items, s.totalCount),
  error: (r, s) => r.error(s.code, s.message, s.causes, s.retryable),
  hint: (r, s) => r.hint(s.hint),
  recoveryHint: (r, s) => r.recoveryHint(s.tool, s.reason),
  truncationHint: (r, s) => r.truncationHint(s.hint),
  humanContent: (r, s) => r.humanContent(s.text),
  alreadyDone: (r, s) => r.alreadyDone(s.operation, s.summary),
  partialSuccess: (r, s) => r.partialSuccess(s.name, s.completed, s.failed, s.skipped),
  pipeline: (r, s) => r.pipeline(s.name, s.steps),
  status: (r, s) => r.status(s.toolName, s.description, s.items),
}

describe('Rust/JS parity corpus', () => {
  it('has the cases the Rust side checks', () => assert.ok(corpus.cases.length >= 15, `${corpus.cases.length} cases`))

  for (const c of corpus.cases) {
    it(`${c.name}: ${c.note}`, () => {
      const r = new AgentResponse(c.typeName)
      for (const step of c.steps) {
        const apply = steps[step.op]
        assert.ok(apply, `unknown op ${step.op}`)
        apply(r, step)
      }
      assert.equal(r.renderText(), c.text, 'text')
      assert.equal(r.renderJson(), c.json, 'json')
      assert.equal(r.renderFor('user'), c.user, 'user')
    })
  }
})
