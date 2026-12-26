// Universal Music Player: a song's music video follows the song (2.57, `videowin.rs`).
//
// Put into every page of the video's view before the page's own scripts (`webview.rs`).  The
// player says about once a second what the song does (`window.ump({...})`, `webview::Follow`):
//   at       seconds into the song          playing  whether it plays
//   start    where it begins in the video   follow   false: a video of another song (no place to keep)
//   sound    the video is heard, the song is not          volume   the player's volume (0..1)
//   over     the song has ended: the video plays to its end and says so
// The video is silent until the player says otherwise, plays and pauses with the song, is where the
// song is, and begins again when it is shorter than the song.  What the user does on the page comes
// back as "sound", "silence", "play", "pause" and "over"; "shown" says that the video runs, "focus"
// that the page has the keyboard.
//
// It works on YouTube's player, in the player's own page (`videopage.html`: `player`, YouTube's
// documented interface) and on YouTube's pages, whose player has the same calls, and on the video
// of any other page.
(() => {
  'use strict';
  const youtube = /(^|\.)youtube(-nocookie)?\.com$/.test(location.hostname);

  // The highest quality the video has, and no captions, once for each video: afterwards both are as
  // the user sets them in YouTube's own menu.  YouTube's documented interface has neither (its
  // setPlaybackQuality() does nothing since 2019), so this asks YouTube's player as that menu
  // does; should YouTube change it, YouTube chooses the quality itself, as before.
  let settled = '', captionsUntil = 0;
  function settle(p) {
    if (!p || !p.getAvailableQualityLevels || !p.getVideoData || advertising(p)) return;
    const id = (p.getVideoData() || {}).video_id, best = p.getAvailableQualityLevels()[0];
    if (id && id !== settled && best && p.getPlayerState() > 0) {
      settled = id;
      captionsUntil = performance.now() + 8000; // (they come a moment after the video)
      if (p.setPlaybackQualityRange) p.setPlaybackQualityRange(best, best);
    }
    if (performance.now() < captionsUntil && p.isSubtitlesOn && p.isSubtitlesOn()) p.toggleSubtitles();
  }
  const advertising = p => !!(p.classList && p.classList.contains('ad-showing'));

  // YouTube's player inside another page: this is all there is to do there.
  if (window.top !== window) {
    if (youtube && location.pathname.startsWith('/embed/')) setInterval(() => settle(document.getElementById('movie_player')), 500);
    return;
  }

  const say = text => window.ipc.postMessage(text);

  // The video of a page that is not YouTube's, with the same calls.
  const element = v => ({
    is: v, key: v.currentSrc,
    isMuted: () => v.muted, mute: () => { v.muted = true }, unMute: () => { v.muted = false },
    setVolume: n => { v.volume = n / 100 },
    getPlayerState: () => v.ended ? 0 : v.paused ? (v.readyState < 1 ? -1 : 2) : v.readyState < 3 ? 3 : 1,
    getCurrentTime: () => v.currentTime, getDuration: () => isFinite(v.duration) ? v.duration : 0,
    seekTo: t => { v.currentTime = t }, playVideo: () => { v.play().catch(() => {}) }, pauseVideo: () => v.pause(),
  });

  // The player of this page, once it is there.
  function page() {
    if (typeof player === 'object' && player && player.getPlayerState) return player;
    if (youtube) {
      const p = document.getElementById(location.pathname === '/watch' ? 'movie_player' : 'shorts-player');
      return p && p.getPlayerState && (location.pathname === '/watch' || location.pathname.startsWith('/shorts/')) ? p : null;
    }
    let best = null, size = -1;
    for (const v of document.querySelectorAll('video')) {
      const area = v.clientWidth * v.clientHeight;
      if (area > size && !(v.duration < 1)) [best, size] = [v, area];
    }
    return best && element(best);
  }

  let song = null, told = 0;          // what the player said last, and when
  let video = '', was = null;         // the video seen last, and where it was
  let moved = true, turned = true;    // the video has yet to go where the song is; to play or pause as it does
  let sounds = null, volume = null;   // the sound the page was given
  let changed = 0, acted = 0;         // when the sound was changed; when the video was moved, played or paused
  let asked = -1e4;                   // when it was asked to play or pause
  let offset = 0;                     // how far the user has moved the video from the song
  let lead = 0, measure = false, tries = 0; // how long the video takes to go on after a move
  let odd = 0, ended = false, runs = false, focus = false;

  const now = () => performance.now();
  const songAt = () => song.at + (song.playing ? (now() - told) / 1000 : 0);

  window.ump = s => {
    if (song) {
      if (Math.abs(s.at - songAt()) > 1.5) moved = true;
      if (s.playing !== song.playing) [turned, asked] = [true, -1e4];
      if (s.follow && !song.follow) [offset, moved] = [0, true];
      if (!s.over) ended = false;
    }
    [song, told] = [s, now()];
    tick();
  };

  function tick() {
    if (document.hasFocus() !== focus && (focus = !focus)) say('focus');
    const p = page();
    if (!p || !song || !song.sound) {
      // (previews in a list of videos, too)
      document.querySelectorAll('video').forEach(v => { if (!p || p.is === v) v.muted = true });
    }
    if (!p || !song) return;
    settle(p);

    // whose sound is heard; the page's own mute button says so to the player
    const silent = p.isMuted();
    if (sounds !== song.sound) {
      song.sound ? p.unMute() : p.mute();
      [sounds, changed] = [song.sound, now()];
    } else if (silent === song.sound && now() - changed > 1000) {
      say(silent ? 'silence' : 'sound');
      [sounds, changed] = [!silent, now()];
      song.sound = !silent;
    }
    if (volume !== song.volume) {
      volume = song.volume;
      p.setVolume(Math.round(volume * 100));
    }

    const id = p.key || (p.getVideoData && (p.getVideoData() || {}).video_id) || '';
    if (id !== video) {
      // another video on the page
      [video, was, offset, moved, turned, tries, ended, runs] = [id, null, 0, true, true, 0, false, false];
    }
    const state = p.getPlayerState(), length = p.getDuration() || 0, at = p.getCurrentTime() || 0;
    if (state === 1 && !runs && (runs = true)) say('shown');
    const live = p.getVideoData && (p.getVideoData() || {}).isLive;
    if (advertising(p)) {
      was = null; // (YouTube's advertisement runs as it is)
      return;
    }

    // it plays and pauses with the song; while it is heard, the song does as the video too
    // (3: it waits for data, playing or not: it is asked again until it does as the song)
    if (turned) {
      if (song.playing ? state === 1 : state === 2 || state === 5) turned = false;
      else if (now() - asked > (state === 3 ? 2000 : 500) && state !== 0) {
        asked = acted = now();
        song.playing ? p.playVideo() : p.pauseVideo();
      }
    } else if (song.sound && now() - acted > 1500 && !song.over && ((state === 2 && song.playing && at < length - 1) || (state === 1 && !song.playing))) {
      if (++odd === 3) say(state === 2 ? 'pause' : 'play');
    } else odd = 0;

    if (!length || live) return;
    const round = t => { t %= length; return t > length / 2 ? t - length : t < -length / 2 ? t + length : t };
    const place = () => { const t = (song.start + offset + songAt()) % length; return t < 0 ? t + length : t };
    const go = t => {
      p.seekTo(Math.max(0, Math.min(t, length - 0.5)), true);
      [acted, was, measure] = [now(), null, true];
    };

    // (a page's own list of videos does not go on to the next one)
    const v = p.is || (p.querySelector && p.querySelector('video'));
    if (v && v.loop === !!song.over) v.loop = !song.over;
    if (song.over) {
      // the song has ended: a video longer than it goes on to its end, one that repeats does not
      if (!ended && (state === 0 || song.start + offset + song.at >= length)) {
        ended = true;
        say('over');
      }
      return;
    }
    if (state === 0 || (state === 1 && at > length - 0.4)) {
      // its end: from the beginning again (or where the song is, when it was only just opened)
      if (song.playing && now() - acted > 400) {
        go(moved ? place() : 0);
        p.playVideo();
        moved = false;
      }
      return;
    }
    if (!song.follow) [offset, moved] = [at - song.start - songAt(), false];
    if (was && !moved && now() - acted > 1500) {
      // the user went to another place in the video: it goes on from there
      const by = at - was.at - (was.state === 1 ? (now() - was.when) / 1000 : 0);
      if (Math.abs(round(by)) > 1.5) offset += by;
    }
    was = { at, state, when: now() };
    const off = round(at - place());
    if (measure && state === 1 && now() - acted > 300) {
      measure = false;
      tries = Math.abs(off) > 1 ? tries + 1 : 0;
      lead = Math.max(0, Math.min(4, lead - off));
    }
    // (while the video is heard it is moved only with the song: every move is a gap in the sound)
    const late = !song.sound && state === 1 && Math.abs(off) > 1 && tries < 4 && now() - acted > 3000;
    if (state > 0 && state < 5 && (moved || late)) {
      if (Math.abs(off) > 0.7) go(place() + (song.playing ? lead : 0));
      moved = false;
    }
  }
  setInterval(tick, 250);
})();
