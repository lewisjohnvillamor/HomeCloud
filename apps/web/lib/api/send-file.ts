/**
 * Sending one file to the server, whichever way suits its size.
 *
 * A photo goes in one request: a session would be three round trips to
 * move two megabytes. A video goes through a resumable session, because
 * the thing that actually happens on house wifi is that a long upload is
 * interrupted, and starting a 40 GB file again is not an option.
 *
 * The offset always comes from the server, never from a count kept here:
 * what survived a dropped connection is a fact about the server's disk,
 * and guessing it is how a resumable upload corrupts a file.
 */

import {
  appendUploadChunk,
  completeUpload,
  createUploadSession,
  fetchUploadStatus,
  uploadFile,
} from "./endpoints";
import type { ApiResult } from "./client";
import type { Item } from "./types";

/**
 * Above this, a file is sent as a session. Below it, one request is
 * simpler and faster.
 */
export const RESUMABLE_THRESHOLD_BYTES = 8 * 1024 * 1024;

/**
 * How long to wait before each retry of a stalled chunk, in turn. Then
 * the upload gives up. About half a minute in all: long enough for a
 * phone to rejoin Wi-Fi, short enough that a dead server is reported
 * while someone is still looking. Retrying at once, as this used to, spent
 * every attempt inside the same two-second drop.
 */
export const RETRY_DELAYS_MS = [1000, 2000, 4000, 8000, 15000];

function pause(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(resolve, ms);
    signal?.addEventListener(
      "abort",
      () => {
        clearTimeout(timer);
        resolve();
      },
      { once: true },
    );
  });
}

export type UploadProgress = {
  /** Bytes the server has confirmed. */
  sent: number;
  total: number;
};

export async function sendFile(
  input: { library: string; path: string; file: File },
  onProgress?: (progress: UploadProgress) => void,
  signal?: AbortSignal,
  /** For tests: how to wait between retries. */
  timing: { wait?: (ms: number) => Promise<void> } = {},
): Promise<ApiResult<Item>> {
  const wait = timing.wait ?? ((ms: number) => pause(ms, signal));
  const { library, path, file } = input;

  if (file.size <= RESUMABLE_THRESHOLD_BYTES) {
    onProgress?.({ sent: 0, total: file.size });
    const result = await uploadFile(library, path, file, { signal });

    if (result.ok) {
      onProgress?.({ sent: file.size, total: file.size });
    }

    return result;
  }

  const opened = await createUploadSession(
    { library, path, sizeBytes: file.size },
    { signal },
  );
  if (!opened.ok) {
    return opened;
  }

  const session = opened.data.id;
  const chunkSize = Math.max(1, opened.data.maxChunkBytes);
  let offset = opened.data.offset;
  let attempts = 0;

  onProgress?.({ sent: offset, total: file.size });

  while (offset < file.size) {
    const end = Math.min(offset + chunkSize, file.size);
    const sent = await appendUploadChunk(session, offset, file.slice(offset, end), {
      signal,
    });

    if (sent.ok) {
      offset = sent.data.offset;
      attempts = 0;
      onProgress?.({ sent: offset, total: file.size });
      continue;
    }

    // The connection dropped, or this client and the server disagree
    // about where they are. Both are answered the same way: wait a
    // little longer each time, then ask the server what it actually has
    // and continue from there.
    if (signal?.aborted) {
      return sent;
    }
    const delay = RETRY_DELAYS_MS[attempts];
    if (delay === undefined) {
      return sent;
    }
    attempts += 1;
    await wait(delay);

    const status = await fetchUploadStatus(session, { signal });
    if (!status.ok) {
      // Still unreachable. The next chunk attempt is the next try; a
      // failed status check is not a reason to give up early.
      continue;
    }

    if (status.data.offset !== offset) {
      offset = status.data.offset;
      onProgress?.({ sent: offset, total: file.size });
    }
  }

  return completeUpload(session, { signal });
}
