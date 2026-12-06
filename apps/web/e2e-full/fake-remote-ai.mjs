// A stand-in for a remote model, for the full-stack journeys (ADR 0008).
//
// Speaks just enough of Anthropic's Messages API to answer a question
// with search filters, and remembers every request body so a journey can
// check what left the server. Never used outside tests.
import { createServer } from "node:http";

const port = Number(process.env.FAKE_REMOTE_AI_PORT ?? 8091);
const STOP = new Set(["where", "about", "documents", "document", "photos", "find", "with", "from", "that"]);
const received = [];

function filtersFor(question) {
  const words = question
    .toLowerCase()
    .split(/[^a-z0-9]+/)
    .filter((word) => word.length > 3 && !STOP.has(word));
  return {
    words: words.join(" "),
    kind: /document/.test(question) ? "documents" : "any",
    from: null,
    to: null,
  };
}

createServer((request, response) => {
  if (request.method === "GET" && request.url === "/received") {
    response.writeHead(200, { "content-type": "application/json" });
    response.end(JSON.stringify(received));
    return;
  }
  if (request.method === "GET") {
    response.writeHead(200).end("ok");
    return;
  }

  let body = "";
  request.on("data", (chunk) => (body += chunk));
  request.on("end", () => {
    received.push(body);
    const message = JSON.parse(body).messages.at(-1).content;
    const question = /<question>([\s\S]*)<\/question>/.exec(message)?.[1] ?? "";
    response.writeHead(200, { "content-type": "application/json" });
    response.end(
      JSON.stringify({
        type: "message",
        role: "assistant",
        stop_reason: "end_turn",
        content: [{ type: "text", text: JSON.stringify(filtersFor(question)) }],
      }),
    );
  });
}).listen(port, "127.0.0.1");
