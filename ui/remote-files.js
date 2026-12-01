// Clips of copied files that are on another computer (Ditto: "Remote Files"), as far as the
// quick-paste and options windows are concerned. popup.js, friends.js and settings.js only call
// in here. The window that shows a fetch is transfer.js.
'use strict';

(function () {
  const D = window.Ditto;
  const { el, t } = D;

  /** The format such a clip has (crates/ditto-core/src/net/remote.rs). */
  const FORMAT = 'remote_files';

  const isRemote = (clip) => !!clip && Array.isArray(clip.formats) && clip.formats.includes(FORMAT);

  /**
   * The lines of a clip of files for the list: its paths, and where the files are, which Ditto
   * writes under the description of a received clip as "(COMPUTER)(address)".
   */
  function lines(clip) {
    const all = String(clip.description || '').split('\n').filter(Boolean);
    const last = all[all.length - 1] || '';
    if (!isRemote(clip)) return { files: all, from: '' };
    // The option that adds the line may be off, or the user may have given the clip a title.
    if (all.length < 2 || !/^\(.*\)\(\d+\.\d+\.\d+\.\d+\)$/.test(last)) return { files: all, from: t('On another computer') };
    return { files: all.slice(0, -1), from: last };
  }

  /** What to say of copying these clips to the clipboard at once, or '' if it is not done at once. */
  function copied(clips, text) {
    // The files come first. The app says when they are on the clipboard.
    return clips.some(isRemote) ? '' : text;
  }

  /** For the preview: where the files of a clip are. `details` is what `clip_details` answers. */
  function origin(details) {
    const from = details && details.remote_files;
    if (!from) return null;
    return el('p', 'muted', t('These files are on {name} ({address}). They are fetched when you paste the clip.', { name: from.computer, address: from.address }));
  }

  /**
   * The "Remote Files" box of Ditto's Friends page: how the computer that has the files is found.
   * `ctx` is what friends.js builds its page with: { draft, changed, section }.
   */
  function options({ draft, changed, section }) {
    const net = draft.network;
    // Options saved by a version that could not fetch files yet say nothing about it.
    if (!net || net.request_files_using_ip === undefined) return null;
    const group = el('div', 'chips');
    group.setAttribute('role', 'radiogroup');
    group.setAttribute('aria-label', t('Remote Files'));
    const choice = (usingIp, label) => {
      const input = el('input');
      input.type = 'radio';
      input.name = 'request-files';
      input.checked = !!net.request_files_using_ip === usingIp;
      input.addEventListener('change', () => { if (input.checked) changed('network.request_files_using_ip', usingIp); });
      const wrap = el('label', 'check');
      wrap.append(input, label);
      return wrap;
    };
    group.append(choice(true, t('Request using IP Address')), choice(false, t('Request using Host Name')));
    return section(
      t('Remote Files'),
      el('p', 'hint', t('Of copied files only the list is sent. The files themselves are fetched from the other computer when the clip is pasted.')),
      group,
      el('p', 'hint', t('Host Name: they are requested from the friend under the name or address in the list above, even if its address has changed since. IP Address: from the address the clip came from.')),
      el('p', 'hint', t('Files are only exchanged while receiving is on and only with your friends and the computers you send clips to. A computer can fetch the files of a clip that was sent to it for as long as the clip is in the history. Between two computers with Ditto-RS the files travel encrypted. To and from Ditto itself they do not, because that is how Ditto sends them.')),
    );
  }

  D.remoteFiles = { isRemote, lines, copied, origin, options };
})();
