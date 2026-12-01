// Friends: sending clips to other computers and receiving theirs (Ditto's "Send To" menu and
// its Friends options page). Both windows load this file and use the part they need:
// Ditto.friends.sendToMenu() in the quick-paste window, Ditto.friends.page() in Options.
'use strict';

(function () {
  const D = window.Ditto;
  const { invoke, listen, el, toast, t } = D;

  /** Ditto's friends list has this many rows (MAX_SEND_CLIENTS). */
  const MAX_FRIENDS = 15;

  /** How Ditto writes a friend in the "Send To" menu. */
  const menuLabel = (address, description) => (description ? `(${address}) - ${description}` : address);

  // ---- messages from the network side ------------------------------------------------------
  // The backend reports how a send went, and what arrived, as { text, error }. A failure that
  // comes in while this window is not in front is shown again when the window next opens.

  let missed = null;
  const on = (event, handler) => Promise.resolve().then(() => listen(event, handler)).catch(() => {});

  on('network-message', (e) => {
    const notice = e.payload || {};
    if (!notice.text) return;
    toast(notice.text, notice.error ? 'error' : undefined);
    missed = notice.error && !document.hasFocus() ? { text: notice.text, at: Date.now() } : null;
  });
  on('popup-shown', () => {
    const notice = missed;
    missed = null;
    if (notice && Date.now() - notice.at < 10 * 60 * 1000) setTimeout(() => toast(notice.text, 'error'), 400);
  });

  // ---- "Send To" (quick-paste window) ----------------------------------------------------------

  async function send(ids, to, { description = '', remember = false } = {}) {
    // Ditto's own words while it sends. How it went arrives as a message afterwards.
    toast(t('Sending clip to {name}', { name: to }));
    try {
      await invoke('network_send', { ids, to, description, remember });
    } catch (e) {
      toast(String(e), 'error');
    }
  }

  /** Ditto's "Send to Friend" dialog, opened by "Prompt For Name". */
  function promptDialog(ctx, hasCustomFriends) {
    const name = el('input');
    name.type = 'text';
    name.spellcheck = false;
    name.setAttribute('autocapitalize', 'off');
    name.setAttribute('autocorrect', 'off');
    const description = el('input');
    description.type = 'text';
    const save = el('input');
    save.type = 'checkbox';
    save.checked = true;
    const saveLabel = el('label', 'check');
    saveLabel.append(save, t('Add to "Send To" menu'));
    const clear = el('button', 'btn', t('Clear Custom Send List'));
    clear.type = 'button';
    clear.disabled = !hasCustomFriends;
    clear.style.alignSelf = 'flex-start';

    const body = el('div');
    body.style.display = 'flex';
    body.style.flexDirection = 'column';
    body.style.gap = '8px';
    body.append(ctx.field(t('IP or Host Name'), name), ctx.field(t('Description'), description), saveLabel, clear);

    let dialog = null;
    const ok = () => {
      const to = name.value.trim();
      if (!to) {
        name.focus();
        return;
      }
      dialog.close();
      send(ctx.ids, to, { description: description.value.trim(), remember: save.checked });
    };
    clear.addEventListener('click', async () => {
      dialog.close();
      try {
        await invoke('network_clear_send_to_list');
        toast(t('The custom send list is empty now'));
      } catch (e) {
        toast(String(e), 'error');
      }
    });
    // In a dialog Enter means OK; on this button it means the button.
    clear.addEventListener('keydown', (e) => {
      if (e.key !== 'Enter') return;
      e.preventDefault();
      e.stopPropagation();
      clear.click();
    });
    dialog = ctx.openDialog({
      title: t('Send to Friend'),
      body,
      buttons: [
        { label: t('Cancel'), action: () => dialog.close() },
        { label: t('OK'), primary: true, action: ok },
      ],
      initialFocus: name,
    });
  }

  /**
   * The "Send To" entry of the clip menu, as in Ditto: the friends, the names remembered from
   * "Prompt For Name", and the prompt itself. `ctx` is { settings, ids, openDialog, field, keys }:
   * `keys(command)` is the shortcut a command has.
   */
  function sendToMenu(ctx) {
    const net = (ctx.settings && ctx.settings.network) || {};
    const keys = ctx.keys || (() => '');
    const friends = (net.friends || []).map((f, i) => ({ ...f, number: i + 1 })).filter((f) => f.address).slice(0, MAX_FRIENDS);
    const custom = (net.custom_friends || []).filter((c) => c.name);
    return {
      label: t('Send To'),
      disabled: !ctx.ids.length,
      submenu: () => [
        ...friends.map((f) => ({ label: menuLabel(f.address, f.description), shortcut: keys(`send_to_friend_${f.number}`), action: () => send(ctx.ids, f.address) })),
        '-',
        ...custom.map((c) => ({ label: menuLabel(c.name, c.description), action: () => send(ctx.ids, c.name) })),
        '-',
        { label: t('Prompt For Name'), shortcut: keys('prompt_send_to_friend'), action: () => promptDialog(ctx, custom.length > 0) },
      ],
    };
  }

  // What the shortcuts of these entries do (shortcuts.js, popup.js).

  /** Ditto's "Send to friend 1" to "15": the clips to the friend at that place of the list (from 0). */
  function sendToFriend(index, ctx) {
    const friend = (((ctx.settings && ctx.settings.network) || {}).friends || [])[index];
    if (!friend || !friend.address) toast(t('There is no friend {number} in the options', { number: index + 1 }), 'error');
    else if (ctx.ids.length) send(ctx.ids, friend.address);
  }

  /** Ditto's "Prompt send to friend". */
  function promptToSend(ctx) {
    const custom = ((ctx.settings && ctx.settings.network) || {}).custom_friends || [];
    if (ctx.ids.length) promptDialog(ctx, custom.some((c) => c.name));
  }

  // ---- the Friends page (Options window) ---------------------------------------------------------

  /** The page that is on screen asks for the status again when the listener changes. */
  let refreshStatus = null;
  on('network-status', () => {
    if (refreshStatus) refreshStatus();
  });

  /** What is wrong with a friend's address, or '' (the backend checks again when sending). */
  function addressProblem(address) {
    const parts = address.split(':');
    const port = parts.length === 2 ? Number(parts[1]) : 1;
    const ok = address && !/[\s/]/.test(address) && parts.length <= 2 && parts[0] && /^\d*$/.test(parts[1] || '') && Number.isInteger(port) && port >= 1 && port <= 65535;
    return ok ? '' : t('Enter a computer name or an IPv4 address. A port can follow it, as in office-pc:23444.');
  }

  /** Name the control for screen readers: the helpers of settings.js put the label beside it. */
  function named(row, name) {
    const control = row.querySelector('input, select');
    if (control) {
      control.setAttribute('aria-label', name);
      if (control.type === 'text') {
        control.setAttribute('autocapitalize', 'off');
        control.setAttribute('autocorrect', 'off');
      }
    }
    return row;
  }

  /** `ctx` is what settings.js builds its own pages with: { draft, changed, check, text, number, section, header }. */
  function page(ctx) {
    const { draft, changed, check, text, number, section, header } = ctx;
    if (!draft.network) {
      return [header(t('Friends'), null), section(null, el('p', 'hint', t('This version of Ditto-RS cannot send clips to other computers.')))];
    }
    const net = () => draft.network;

    // -- this computer --
    const computer = el('span', 'path net-value', '…');
    const addresses = el('span', 'path net-value', '…');
    const sendsAs = el('span', 'path net-value', '');
    const status = el('p', 'net-status', '');
    status.setAttribute('role', 'status');
    const counts = el('p', 'hint', '');
    counts.hidden = true;
    const nameRow = el('div', 'row');
    nameRow.append(el('span', 'label', t('Name')), computer);
    const addressRow = el('div', 'row');
    addressRow.append(el('span', 'label', t('Addresses')), addresses);
    // Ditto names a computer in at most 15 capital letters; a longer name is sent cut short.
    const sendsAsRow = el('div', 'row');
    sendsAsRow.append(el('span', 'label', t('Named on the clips it sends')), sendsAs);
    sendsAsRow.hidden = true;
    const refresh = async () => {
      let s = null;
      try {
        s = await invoke('network_status');
      } catch (e) {
        s = null;
      }
      if (!s) {
        computer.textContent = '-';
        addresses.textContent = '-';
        status.textContent = '';
        return;
      }
      computer.textContent = s.host_name || s.computer_name;
      sendsAs.textContent = s.computer_name;
      sendsAsRow.hidden = !s.host_name || s.host_name.toUpperCase() === s.computer_name;
      addresses.textContent = s.addresses.length ? s.addresses.join(', ') : t('No network connection found');
      status.textContent = s.status;
      status.classList.toggle('problem', !!s.problem);
      counts.hidden = !(s.clips_sent || s.clips_received);
      counts.textContent = t('Since Ditto-RS started: {sent} sent, {received} received.', { sent: s.clips_sent, received: s.clips_received });
    };
    refreshStatus = () => {
      if (status.isConnected) refresh();
    };
    refresh();

    // -- what cannot work as the page stands --
    const warning = el('p', 'net-warning', '');
    warning.setAttribute('role', 'alert');
    const updateWarning = () => {
      let message = '';
      if (!net().password) {
        if (net().receive) message = t('Enter a network password. Without one this computer does not listen and nothing is sent.');
        else if (net().friends.length) message = t('Enter a network password. Without one nothing is sent.');
      }
      warning.textContent = message;
      warning.hidden = !message;
    };

    // -- receiving --
    const receive = named(check('network.receive', t('Receive clips from other computers'), t('While this is off, this computer does not listen on the network. (Ditto has the opposite switch, "Disable Receiving Clips".)')), t('Receive clips from other computers'));
    const password = named(text('network.password', t('Network Password'), {
      hint: t('Enter the same password on every computer. There is no built-in password: until you enter one, nothing is sent and nothing is received.'),
    }), t('Network Password'));
    const extra = named(text('network.extra_passwords', t('Receive Passwords'), {
      hint: t('If you are receiving clips from computers where your network password does not match, enter additional network passwords separated by commas.'),
    }), t('Receive Passwords'));
    const onClipboard = named(text('network.put_on_clipboard', t('IP/Computer Names separated by commas'), {
      hint: `${t('When you receive a sent copy, if their IP or computer name is in this list then it will be put on the clipboard. Otherwise it will be in the saved clips to use at a later time.')} ${t('* and ? stand for any characters.')}`,
    }), t('IP/Computer Names separated by commas'));
    const port = named(number('network.port', t('Port'), { min: 1, max: 65535 }), t('Port'));
    port.append(el('p', 'hint', t('Ditto uses 23443. This computer listens on this port and friends are reached on it unless their address names another, as in office-pc:23444.')));
    const listenOn = named(text('network.bind_address', t('Listen on'), {
      placeholder: '*',
      hint: t('* is every address of this computer. Enter one of its addresses to listen on that one only.'),
    }), t('Listen on'));
    // Ditto greys out the clipboard list while receiving is disabled.
    const followReceive = () => {
      onClipboard.querySelector('input').disabled = !net().receive;
      updateWarning();
    };
    receive.querySelector('input').addEventListener('change', followReceive);
    password.querySelector('input').addEventListener('input', updateWarning);

    // -- the friends list --
    const friendsBox = el('div');
    let editing = null; // { index } while "Friend Details" is open; index -1 = a new friend

    const renderFriends = (focus) => {
      friendsBox.textContent = '';
      const friends = net().friends;
      if (friends.length) {
        const table = el('table', 'friends');
        const head = el('tr');
        for (const title of ['', t('Send All Copies'), t('IP/Name'), t('Descriptions'), '']) {
          const th = el('th', null, title);
          th.scope = 'col';
          head.append(th);
        }
        const thead = el('thead');
        thead.append(head);
        const tbody = el('tbody');
        friends.forEach((friend, index) => {
          const tr = el('tr');
          const actions = el('td', 'actions');
          const edit = el('button', 'btn small', t('Edit'));
          edit.type = 'button';
          edit.setAttribute('aria-label', t('Edit {name}', { name: friend.address }));
          edit.addEventListener('click', () => openEditor(index));
          const remove = el('button', 'btn small danger', t('Remove'));
          remove.type = 'button';
          remove.setAttribute('aria-label', t('Remove {name}', { name: friend.address }));
          remove.addEventListener('click', () => {
            editing = null;
            changed('network.friends', net().friends.filter((_, i) => i !== index));
            updateWarning();
            renderFriends('add');
          });
          actions.append(edit, remove);
          // Each cell carries its column's name: in a narrow window the columns become lines.
          const cell = (className, column, value) => {
            const td = el('td', className, value);
            td.dataset.label = column;
            return td;
          };
          const numberCell = el('td', 'number', String(index + 1));
          numberCell.dataset.friend = t('Friend');
          tr.append(
            numberCell,
            cell(null, t('Send All Copies'), friend.send_all ? t('Yes') : t('No')),
            cell('address', t('IP/Name'), friend.address),
            cell(friend.description ? null : 'none', t('Descriptions'), friend.description || ''),
            actions,
          );
          tr.addEventListener('dblclick', () => openEditor(index));
          tbody.append(tr);
        });
        table.append(thead, tbody);
        friendsBox.append(table);
      } else {
        friendsBox.append(el('p', 'hint', t('No friends yet. Add the computers you want to send clips to.')));
      }

      const bar = el('div', 'buttons');
      const add = el('button', 'btn', t('Add Friend…'));
      add.type = 'button';
      add.disabled = friends.length >= MAX_FRIENDS || !!editing;
      add.addEventListener('click', () => openEditor(-1));
      bar.append(add, el('span', 'hint', t('{count} of {max}', { count: friends.length, max: MAX_FRIENDS })));
      friendsBox.append(bar);
      if (editing) friendsBox.append(editor());
      if (focus === 'add') add.focus();
      else if (typeof focus === 'number') {
        const row = friendsBox.querySelectorAll('tbody tr')[focus];
        if (row) row.querySelector('button').focus();
      }
    };

    const openEditor = (index) => {
      editing = { index };
      renderFriends();
      const first = friendsBox.querySelector('.friend-editor input[type="text"]');
      if (first) first.focus();
    };

    /** Ditto's "Friend Details" dialog, shown under the list. */
    const editor = () => {
      const index = editing.index;
      const friend = index >= 0 ? net().friends[index] : { address: '', description: '', send_all: false };
      const box = el('div', 'friend-editor');
      box.setAttribute('role', 'group');
      box.setAttribute('aria-label', t('Friend Details'));
      const sendAll = el('input');
      sendAll.type = 'checkbox';
      sendAll.checked = !!friend.send_all;
      const sendAllLabel = el('label', 'check');
      sendAllLabel.append(sendAll, t('Send All Copies to this friend'));
      const address = el('input');
      address.type = 'text';
      address.value = friend.address;
      address.spellcheck = false;
      address.setAttribute('autocapitalize', 'off');
      address.setAttribute('autocorrect', 'off');
      const description = el('input');
      description.type = 'text';
      description.value = friend.description || '';
      const field = (label, input) => {
        const wrap = el('label', 'field');
        wrap.append(el('span', null, label), input);
        return wrap;
      };
      const error = el('p', 'bad', '');
      error.setAttribute('role', 'alert');
      error.hidden = true;
      const close = (focus) => {
        editing = null;
        renderFriends(focus);
      };
      const ok = () => {
        const next = { address: address.value.trim(), description: description.value.trim(), send_all: sendAll.checked };
        const problem = addressProblem(next.address);
        if (problem) {
          error.textContent = problem;
          error.hidden = false;
          address.focus();
          return;
        }
        const friends = net().friends.slice();
        if (index >= 0) friends[index] = next;
        else friends.push(next);
        changed('network.friends', friends);
        updateWarning();
        close(index >= 0 ? index : friends.length - 1);
      };
      const buttons = el('div', 'buttons');
      const okButton = el('button', 'btn primary', t('OK'));
      okButton.type = 'button';
      okButton.addEventListener('click', ok);
      const cancel = el('button', 'btn', t('Cancel'));
      cancel.type = 'button';
      cancel.addEventListener('click', () => close(index >= 0 ? index : 'add'));
      buttons.append(okButton, cancel);
      box.addEventListener('keydown', (e) => {
        if (e.key === 'Escape') {
          e.preventDefault();
          close(index >= 0 ? index : 'add');
        } else if (e.key === 'Enter' && e.target.tagName === 'INPUT' && e.target.type === 'text') {
          e.preventDefault();
          ok();
        }
      });
      box.append(el('h3', null, t('Friend Details')), sendAllLabel, field(t('IP/Name'), address), field(t('Description'), description), error, buttons);
      return box;
    };

    renderFriends();
    followReceive();

    return [
      header(t('Friends'), t('Send clips to your other computers and receive theirs. Ditto on Windows can be a friend too.')),
      section(
        t('This computer'),
        nameRow,
        addressRow,
        sendsAsRow,
        status,
        counts,
        el('p', 'hint', t('On the other computer, add this one as a friend by its name or by one of these addresses.')),
      ),
      section(t('Receiving and passwords'), warning, receive, password, extra, onClipboard, port, listenOn),
      section(
        t('Friends'),
        el('p', 'hint', t('If Send All Copies is selected then all copies from this computer will be sent to the other computer. If that is not selected then it will just be in the right click menu to send a copy to that computer.')),
        friendsBox,
      ),
      D.remoteFiles ? D.remoteFiles.options({ draft, changed, section }) : null,
      section(
        null,
        named(check('network.log_send_receive', t('Log Send Receive Commands')), t('Log Send Receive Commands')),
        named(check('network.append_sender_to_description', t('Append Computer Name and IP when receiving clips')), t('Append Computer Name and IP when receiving clips')),
        named(check('network.show_received_message', t('Show message that we received a manual sent clip')), t('Show message that we received a manual sent clip')),
      ),
      section(
        null,
        el('p', 'hint', t('Clips travel encrypted with the network password, in the way Ditto encrypts them. Anyone who knows the password and can reach this computer can send it clips, so use this on a network you trust, with a password that is hard to guess.')),
      ),
    ];
  }

  /**
   * The app changed the settings while the Options window has edits of its own: the names
   * remembered by "Prompt For Name" are not edited there, so the newest list is taken over.
   */
  function adoptApplied(draft, applied) {
    if (draft && draft.network && applied && applied.network) draft.network.custom_friends = applied.network.custom_friends;
  }

  D.friends = { sendToMenu, sendToFriend, promptToSend, page, adoptApplied, menuLabel };
})();
