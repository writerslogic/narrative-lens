import assert from 'node:assert/strict';
import { request as httpRequest } from 'node:http';

export function localModelTimeout() {
  const ms = Number(process.env.LENS_LOCAL_MODEL_TIMEOUT_MS ?? 240000);
  assert.ok(Number.isInteger(ms) && ms >= 1000 && ms <= 900000);
  return ms;
}

export async function localModelResponse(url, { method, headers, body, signal }) {
  const response = await new Promise((resolve, reject) => {
    const request = httpRequest(url, { method, headers: { ...headers, 'content-length': Buffer.byteLength(body) }, signal }, resolve);
    request.on('error', reject).end(body);
  });
  const chunks = [];
  let size = 0;
  for await (const chunk of response) {
    size += chunk.length;
    if (size > 512 * 1024) throw new TypeError('Local model response exceeds its byte limit');
    chunks.push(chunk);
  }
  const status = response.statusCode;
  return { status, ok: status >= 200 && status < 300, json: async () => JSON.parse(Buffer.concat(chunks).toString('utf8')) };
}

export function studyProvider(endpoint, model) {
  const textFormat = endpoint === 'horde-text';
  const anonymous = endpoint === 'horde' || textFormat;
  const port = Number(endpoint);
  assert.ok(anonymous ? model === 'Qwen/Qwen3.8-Flash-Next' : Number.isInteger(port) && port > 1023 && port < 65536);
  const timeoutMs = anonymous ? 240000 : localModelTimeout();
  const url = anonymous ? 'https://oai.aihorde.net/v1/chat/completions' : `http://127.0.0.1:${port}/v1/chat/completions`;
  return async (request, { signal }) => {
    const body = textFormat ? {
      model, temperature: 0, max_tokens: Math.min(1280, request.max_tokens),
      messages: request.messages.map((message, i) => i === 0 ? { ...message, content: message.content +
        '\nReturn only one JSON object matching this schema, with no Markdown fence or commentary.\n' +
        JSON.stringify(request.response_format.json_schema.schema) } : message),
    } : { ...request, temperature: 0, seed: 20261202,
      ...(anonymous ? { max_tokens: Math.min(1280, request.max_tokens), reasoning_effort: 'medium',
        horde: { include_reasoning: false, context_fit: 'grow' } } : {}),
    };
    const init = { method: 'POST', signal: AbortSignal.any([signal, AbortSignal.timeout(timeoutMs)]),
      headers: { 'content-type': 'application/json', ...(anonymous ? { 'X-Title': 'Narrative Lens public corpus study' } : {}) },
      body: JSON.stringify(body) };
    let response;
    try {
      response = await (anonymous ? fetch(url, init) : localModelResponse(url, init));
    } catch (error) {
      signal.throwIfAborted();
      if (anonymous) throw error;
      throw new TypeError('Local model transport failed', { cause: error });
    }
    if (anonymous && response.status === 429) {
      const wait = Number(response.headers.get('retry-after') ?? 15);
      if (Number.isFinite(wait) && wait <= 60) {
        await response.body?.cancel();
        await new Promise(resolve => setTimeout(resolve, Math.max(5, wait) * 1000));
        response = await fetch(url, init);
      }
    }
    if (!response.ok) {
      const detail = await response.json().catch(() => null);
      const code = detail?.error?.code;
      const message = `Model endpoint HTTP ${response.status}${typeof code === 'string' && /^\w{1,64}$/.test(code) ? ` (${code})` : ''}`;
      if (anonymous) throw new Error(message);
      throw new TypeError(message);
    }
    const decoded = await response.json();
    if (anonymous) assert.equal(decoded.model, model);
    return decoded;
  };
}
