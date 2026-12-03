"""One LRCLIB worker per app (2.6, item 1y of docs/player-spec.md).

LRCLIB asks programs to send one request at a time.  Until 2.6 the lyrics window and
"Download lyrics while scanning" (2.0) each had a thread with a client of its own, so the
window had to refuse to start while the scan's worker had songs left ("Lyrics are being
downloaded for the songs of the scan; wait for them or stop the scan first"), which could
take hours after the library was scanned.  Now an app has one `LyricsQueue`: one thread
with one `LrclibClient`, which looks up

- the songs the user asks for (`submit()`: Get lyrics, the lyrics window, an album, the
  whole library), first, one job after the other in the order they came, and
- the songs of the scan (`new_batch()` and `add()`) whenever no job waits: the batch
  pauses after the song it is looking up when a job comes, and carries on after it.

The client is the same for both, so its pauses between requests and a server's
Retry-After hold across them.  The songs a batch has left are counted from its own queue
(`Batch.left`), so the count is zero once the queue is empty, whatever happened to the
songs (saved, not found, skipped, failed, stopped or removed).  `stop_batch()` stops only
the batch (the scan goes on); a job stops when its own event is set.

Events: a job's `post` gets ("start", path), ("done", outcome) and ("finished", stopped),
as the lyrics window's own worker posted them before; a batch's `post` gets
("scan_lyrics", batch, outcome) after each of its songs (outcome None when the song was
stopped).  Nothing here touches Tk, so the tests drive it directly
(tests/test_lyrics_queue_26.py); the Rust twin is rust/crates/core/src/lyricsqueue.rs."""

import collections
import threading
from typing import Callable, Deque, Dict, Iterable, List, Optional, Tuple

from . import applog
from . import lyrics as lyrics_mod

# the sentence of a song whose lookup ended with an error nobody expected (logged in full)
UNEXPECTED = "The lyrics could not be looked up: {error}"

Post = Callable[[tuple], None]


class Job:
    """Songs the user asked for, looked up before the scan's songs."""

    def __init__(self, paths: Iterable[str], cfg, results: Optional[dict], stop: Optional[threading.Event],
                 post: Optional[Post]):
        self.paths: List[str] = list(paths)
        self.cfg = cfg
        self.results: Dict[str, object] = dict(results or {})
        self.stop = stop if stop is not None else threading.Event()
        self.post: Post = post or (lambda event: None)


class Batch:
    """The songs of one scan ("Download lyrics while scanning").  `total` songs were added,
    `done` of them were looked up (`saved` with lyrics saved, `not_found` without any on
    LRCLIB); `left`, `paused` and `stopped` are read under the queue's lock."""

    def __init__(self, owner: "LyricsQueue", cfg, post: Optional[Post]):
        self._owner = owner
        self.cfg = cfg
        self.post: Post = post or (lambda event: None)
        self.todo: Deque[Tuple[str, object]] = collections.deque()
        self.seen: set = set()
        self.stop_event = threading.Event()
        self.total = self.done = self.saved = self.not_found = 0
        self.current: Optional[str] = None

    @property
    def left(self) -> int:
        """Songs still to do: those waiting and the one being looked up."""
        with self._owner._cv:
            return len(self.todo) + (self.current is not None)

    @property
    def paused(self) -> bool:
        """Waiting for the user's songs (a job runs or waits) with songs of its own left."""
        with self._owner._cv:
            return bool(self.todo) and self._owner._job_waits() and not self.stop_event.is_set()

    @property
    def stopped(self) -> bool:
        return self.stop_event.is_set()

    def stop(self) -> None:
        self._owner.stop_batch(self)


class LyricsQueue:
    """The app's one LRCLIB worker: the user's jobs first, then the scan's batch."""

    def __init__(self, make_client: Optional[Callable[[str], "lyrics_mod.LrclibClient"]] = None):
        self._cv = threading.Condition()
        self._jobs: Deque[Job] = collections.deque()
        self._job: Optional[Job] = None  # the job being looked up
        self.batch: Optional[Batch] = None
        self._thread: Optional[threading.Thread] = None
        self._closed = False
        self._make_client = make_client or (lambda server: lyrics_mod.LrclibClient(server))
        self._client: Optional["lyrics_mod.LrclibClient"] = None
        self._server: Optional[str] = None

    # ---- what the apps call (any thread) --------------------------------------------
    def submit(self, paths: Iterable[str], cfg, results: Optional[dict] = None,
               stop: Optional[threading.Event] = None, post: Optional[Post] = None) -> Job:
        """Look these songs up before any song of the scan (after the song it is doing)."""
        job = Job(paths, cfg, results, stop, post)
        with self._cv:
            self._jobs.append(job)
            self._cv.notify_all()
        self._ensure_thread()
        return job

    def new_batch(self, cfg, post: Optional[Post] = None) -> Batch:
        """A new scan's batch; the previous batch stops (after the song it is doing)."""
        with self._cv:
            if self.batch is not None:
                self._stop(self.batch)
            self.batch = Batch(self, cfg, post)
            return self.batch

    def add(self, batch: Batch, path: str, result=None) -> bool:
        """Queue a song of the scan (once; never for a stopped or replaced batch)."""
        with self._cv:
            if batch is not self.batch or batch.stop_event.is_set() or self._closed or path in batch.seen:
                return False
            batch.seen.add(path)
            batch.todo.append((path, result))
            batch.total += 1
            self._cv.notify_all()
        self._ensure_thread()
        return True

    def remove(self, batch: Batch, gone: Callable[[str], bool]) -> int:
        """Take the queued songs for which `gone(path)` holds out of the batch (songs
        removed from the list); they no longer count as left or as added."""
        with self._cv:
            keep = [(p, r) for p, r in batch.todo if not gone(p)]
            n = len(batch.todo) - len(keep)
            batch.todo.clear()
            batch.todo.extend(keep)
            batch.total -= n
            return n

    def stop_batch(self, batch: Optional[Batch] = None) -> None:
        """Stop the batch (the song it is looking up is broken off); jobs go on."""
        with self._cv:
            b = batch or self.batch
            if b is not None:
                self._stop(b)
            self._cv.notify_all()

    def busy(self) -> bool:
        """Whether anything is being looked up or waits."""
        with self._cv:
            b = self.batch
            return (self._job_waits() or (b is not None and (bool(b.todo) or b.current is not None)))

    def close(self) -> None:
        """The app quits: every job and the batch stop, and the thread ends."""
        with self._cv:
            self._closed = True
            for job in list(self._jobs) + ([self._job] if self._job else []):
                job.stop.set()
            if self.batch is not None:
                self._stop(self.batch)
            self._cv.notify_all()

    # ---- the worker thread -----------------------------------------------------------
    def _job_waits(self) -> bool:
        return self._job is not None or bool(self._jobs)

    @staticmethod
    def _stop(batch: Batch) -> None:
        batch.stop_event.set()
        batch.todo.clear()

    def _ensure_thread(self) -> None:
        with self._cv:
            if self._closed or (self._thread is not None and self._thread.is_alive()):
                return
            self._thread = threading.Thread(target=self._run, daemon=True, name="realhires-lyrics")
            self._thread.start()

    def _take(self):
        """The next thing to do: ("job", job), ("batch", batch, path, result) or None (closed)."""
        with self._cv:
            while True:
                if self._closed:
                    return None
                if self._jobs:  # the user's songs first
                    self._job = self._jobs.popleft()
                    return ("job", self._job)
                b = self.batch
                if b is not None and b.todo and not b.stop_event.is_set():
                    path, result = b.todo.popleft()
                    b.current = path
                    return ("batch", b, path, result)
                self._cv.wait()

    def _run(self) -> None:
        while True:
            item = self._take()
            if item is None:
                with self._cv:
                    jobs, self._jobs = list(self._jobs), collections.deque()
                for job in jobs:
                    job.post(("finished", True))
                return
            if item[0] == "job":
                try:
                    self._run_job(item[1])
                finally:
                    with self._cv:
                        self._job = None
                continue
            _, b, path, result = item
            out = self._fetch(path, b.cfg, result, b.stop_event)
            with self._cv:
                b.current = None
                if out is not None:
                    b.done += 1
                    if out.saved:
                        b.saved += 1
                    elif out.status == lyrics_mod.NOT_FOUND:
                        b.not_found += 1
            b.post(("scan_lyrics", b, out))

    def _run_job(self, job: Job) -> None:
        stopped = False
        for path in job.paths:
            if job.stop.is_set() or self._closed:
                stopped = True
                break
            job.post(("start", path))
            out = self._fetch(path, job.cfg, job.results.get(path), job.stop)
            if out is None:
                stopped = True
                break
            job.post(("done", out))
        job.post(("finished", stopped or job.stop.is_set()))

    def _fetch(self, path: str, cfg, result, stop: threading.Event) -> Optional["lyrics_mod.LyricsOutcome"]:
        """One song through the one client; None when `stop` broke it off."""
        server = getattr(cfg, "lyrics_server", lyrics_mod.DEFAULT_SERVER)
        if self._client is None or self._server != server:
            self._client, self._server = self._make_client(server), server
        client = self._client
        client.stop = stop
        try:
            return lyrics_mod.fetch_for_file(path, client, cfg, result)
        except lyrics_mod.LyricsStopped:
            return None
        except Exception as exc:  # noqa: BLE001  one song never ends the worker
            applog.failure("lyrics", path, exc)
            return lyrics_mod.LyricsOutcome(path, lyrics_mod.FAILED,
                                            UNEXPECTED.format(error=applog.exception_text(exc)))
        finally:
            client.stop = None
