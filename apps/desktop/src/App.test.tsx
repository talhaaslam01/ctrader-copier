import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { createMockBackend, MOCK_LOGINS } from './api/mock';
import App from './App';
import { render } from '@testing-library/react';


describe('App (mock backend)', () => {
  it('starts in dry run from the dashboard and stops again', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    expect(await screen.findByTestId('copier-state')).toHaveTextContent('Stopped');
    // Accounts load once signed in.
    expect(await screen.findByText(String(MOCK_LOGINS.master))).toBeInTheDocument();

    await userEvent.click(screen.getByRole('button', { name: /start dry run/i }));
    await waitFor(() => expect(screen.getByTestId('copier-state')).toHaveTextContent('Dry run'));
    expect(screen.getByTestId('status-badge')).toHaveTextContent('Dry run');
    expect((await backend.status()).mode).toBe('dryRun');

    await userEvent.click(screen.getByRole('button', { name: /^stop$/i }));
    // Feedback at once: stopping, and Stop can't be pressed twice.
    expect(screen.getByTestId('copier-state')).toHaveTextContent('Stopping…');
    expect(screen.getByTestId('stop-button')).toBeDisabled();
    await waitFor(() => expect(screen.getByTestId('copier-state')).toHaveTextContent('Stopped'));
    // The reply to Stop ("stopping") arrives after the "stopped" event: it must not win.
    await new Promise((r) => setTimeout(r, 300));
    expect(screen.getByTestId('copier-state')).toHaveTextContent('Stopped');
  });

  it('requires the master login before going live', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    const goLive = await screen.findByRole('button', { name: /go live/i });
    await waitFor(() => expect(goLive).toBeEnabled());
    await userEvent.click(goLive);
    const dialog = await screen.findByRole('dialog');
    const confirm = within(dialog).getByRole('button', { name: /start live copying/i });
    expect(confirm).toBeDisabled();
    await userEvent.type(within(dialog).getByLabelText(/type the master login/i), String(MOCK_LOGINS.master));
    await userEvent.click(confirm);
    await waitFor(() => expect(screen.getByTestId('copier-state')).toHaveTextContent('Live copying'));
    expect((await backend.status()).mode).toBe('live');
  });

  it('panic closes copies after confirmation and pauses copying', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    const start = await screen.findByRole('button', { name: /start dry run/i });
    await waitFor(() => expect(start).toBeEnabled());
    await userEvent.click(start);
    await userEvent.click(await screen.findByRole('button', { name: /^panic$/i }));
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByText(/manual trades/i)).toBeInTheDocument();
    await userEvent.click(within(dialog).getByRole('button', { name: /close all copies/i }));
    expect(await screen.findByTestId('paused-note')).toBeInTheDocument();
    expect((await backend.snapshot()).paused).toBe(true);
    // The copier's loss guard shows on the follower's account card.
    expect(screen.getByTestId(`account-${MOCK_LOGINS.followerB}`)).toHaveTextContent('Guard active');
    // The panic warning raised a desktop notification.
    await waitFor(() => expect(backend.sentNotifications.some((n) => n.body.startsWith('PANIC'))).toBe(true));
  });

  it('checks for updates on startup and downloads from Settings', async () => {
    window.localStorage.clear();
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    expect(await screen.findByTestId('update-badge')).toHaveTextContent('v0.2.0');
    expect(await screen.findByText(/Version 0\.1\.0/)).toBeInTheDocument();
    await userEvent.click(screen.getByTestId('update-badge'));
    expect(await screen.findByTestId('update-notes')).toHaveTextContent('Trade history');
    await userEvent.click(screen.getByRole('button', { name: /download v0\.2\.0/i }));
    expect(backend.openedUrls[0]).toContain('/releases/tag/v0.2.0');
    // Checked today: no automatic check on the next start.
    expect(Number(window.localStorage.getItem('copier.updateCheckedAt'))).toBeGreaterThan(0);
  });

  it('toggles start with Windows and alert preferences', async () => {
    window.localStorage.clear();
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    await userEvent.click(await screen.findByText('Settings'));
    const auto = within(await screen.findByTestId('autostart-switch').then((el) => el.closest('.mantine-Switch-root') as HTMLElement)).getByRole('switch');
    await waitFor(() => expect(auto).toBeEnabled());
    await userEvent.click(auto);
    await waitFor(async () => expect(await backend.autostartEnabled()).toBe(true));
    await userEvent.click(screen.getByRole('switch', { name: /desktop notifications/i }));
    expect(JSON.parse(window.localStorage.getItem('copier.alerts')!).notifications).toBe(false);
  });

  it('explains that closing quits when there is no system tray', async () => {
    window.localStorage.clear();
    render(<App backend={createMockBackend({ autoplay: false, trayAvailable: false })} />);
    await userEvent.click(await screen.findByText('Settings'));
    expect(await screen.findByText(/no system tray on this desktop/i)).toBeInTheDocument();
    const toggle = screen.getByRole('switch', { name: /keep running in the tray/i });
    expect(toggle).toBeDisabled();
    expect(toggle).not.toBeChecked();
    // The saved preference is kept for desktops that have a tray.
    expect(JSON.parse(window.localStorage.getItem('copier.alerts') ?? '{"closeToTray":true}').closeToTray).toBe(true);
  });

  it('reloads balances shortly after trade activity, quietly', async () => {
    const backend = createMockBackend({ autoplay: false });
    const accounts = vi.spyOn(backend, 'accounts');
    render(<App backend={backend} />);
    await waitFor(() => expect(accounts).toHaveBeenCalledTimes(1));
    expect(await screen.findByText(String(MOCK_LOGINS.master))).toBeInTheDocument();

    // A warning doesn't touch balances; a master close does (once, after a short delay).
    backend.emitActivity({ type: 'warning', message: 'just a warning' });
    backend.emitActivity({ type: 'masterChange', description: 'master closed #1 EURUSD (manual)' });
    backend.emitActivity({ type: 'masterChange', description: 'master closed #2 EURUSD (SL/TP)' });
    await waitFor(() => expect(accounts).toHaveBeenCalledTimes(2), { timeout: 4000 });
    await new Promise((r) => setTimeout(r, 300));
    expect(accounts).toHaveBeenCalledTimes(2);
    expect(screen.getByText(String(MOCK_LOGINS.master))).toBeInTheDocument();
  });

  it('shows live balance and equity pushed by the account monitor', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    expect(await screen.findByText(String(MOCK_LOGINS.master))).toBeInTheDocument();
    backend.emitAccountsLive([{ login: MOCK_LOGINS.master, balance: 10391.5, equity: 10379.25, openPositions: 1, risk: null }]);
    expect(await screen.findByText(/Equity\s+10,379\.25/)).toBeInTheDocument();
    // Still open at exactly 0.00 floating P/L: the equity line stays.
    backend.emitAccountsLive([{ login: MOCK_LOGINS.master, balance: 10391.5, equity: 10391.5, openPositions: 1, risk: null }]);
    expect(await screen.findByText(/Equity\s+10,391\.50\s+\(0\.00\)/)).toBeInTheDocument();
    // Closed: the balance changes and the equity line goes away.
    backend.emitAccountsLive([{ login: MOCK_LOGINS.master, balance: 10380.0, equity: 10380.0, openPositions: 0, risk: null }]);
    expect(await screen.findByText(/10,380\.00/)).toBeInTheDocument();
    expect(screen.queryByText(/Equity\s+10,3/)).not.toBeInTheDocument();
  });

  it('shows every account with today\'s P/L and FTMO limits on the dashboard', async () => {
    render(<App backend={createMockBackend({ autoplay: false })} />);
    // The master too, not only followers, and while the copier is stopped.
    const master = await screen.findByTestId(`account-${MOCK_LOGINS.master}`);
    await waitFor(() => expect(within(master).getByTestId(`today-${MOCK_LOGINS.master}`)).toHaveTextContent('Today+141.50'));
    expect(within(master).getByText('Within limits')).toBeInTheDocument();
    // Daily floor: 10,250 at the start of the day − 5% of the 10,000 account; max: 10,000 − 10%.
    expect(within(master).getByText('Limit at 9,750.00')).toBeInTheDocument();
    expect(within(master).getByText('Limit at 9,000.00')).toBeInTheDocument();
    // Kept short: no broker line, no account-size line unless it needs attention.
    expect(within(master).queryByText(/FTMO Platform/)).not.toBeInTheDocument();
    expect(within(master).queryByText(/Account size/)).not.toBeInTheDocument();
    expect(screen.queryByTestId(`size-warning-${MOCK_LOGINS.master}`)).not.toBeInTheDocument();
    // A follower close to its daily limit is flagged even with the copier stopped.
    expect(within(screen.getByTestId(`account-${MOCK_LOGINS.followerB}`)).getByText('Near a limit')).toBeInTheDocument();
  });

  it('warns on the card when the account size falls back to the balance at start', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    await screen.findByTestId(`today-${MOCK_LOGINS.master}`);
    const risk = { balance: 10391.5, equity: 10391.5, dayStartBalance: 10391.5, accountSize: 10391.5, accountSizeSource: 'startingBalance' as const, dailyFloor: 9872, maxFloor: 9352, dailyUsedPct: 0, maxUsedPct: 0, blocked: null };
    backend.emitAccountsLive([{ login: MOCK_LOGINS.master, balance: 10391.5, equity: 10391.5, openPositions: 0, risk }]);
    expect(await screen.findByTestId(`size-warning-${MOCK_LOGINS.master}`)).toHaveTextContent('Set the account size in Copy settings');
    // No open positions: today's P/L without the closed/open split.
    expect(screen.getByTestId(`today-${MOCK_LOGINS.master}`)).toHaveTextContent(/^Today0\.00$/);
  });

  it('shows the trade history from cTrader with totals, copies and missed copies', async () => {
    window.localStorage.clear();
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    await userEvent.click(await screen.findByText('History'));
    expect(await screen.findByText('Trade history')).toBeInTheDocument();
    for (const login of [MOCK_LOGINS.master, MOCK_LOGINS.followerA, MOCK_LOGINS.followerB]) {
      expect(await screen.findByTestId(`history-account-${login}`)).toBeInTheDocument();
    }
    expect(screen.getAllByText(/copy of master #/).length).toBeGreaterThan(0);
    expect(screen.getAllByText(/copied to 2 followers/).length).toBeGreaterThan(0);
    expect(screen.getByText(/not a copy \(opened on this account\)/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('tab', { name: /missed copies/i }));
    expect(await screen.findByText(/max open positions \(5\) reached/i)).toBeInTheDocument();
    expect(screen.getByText('Dry run')).toBeInTheDocument();

    // Today only: fewer trades than the week.
    const week = Number(screen.getByRole('tab', { name: /closed trades/i }).textContent!.match(/\((\d+)\)/)![1]);
    await userEvent.click(screen.getByRole('radio', { name: 'Today' }));
    await waitFor(() => expect(Number(screen.getByRole('tab', { name: /closed trades/i }).textContent!.match(/\((\d+)\)/)![1])).toBeLessThan(week));
  });

  it('shows setup steps when nothing is configured', async () => {
    render(<App backend={createMockBackend({ autoplay: false, configured: false, signedIn: false })} />);
    expect(await screen.findByText(/finish setting up/i)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /start dry run/i })).toBeDisabled();
  });

  it('saves edited copy settings', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    await userEvent.click(await screen.findByText('Copy settings'));
    const card = await screen.findByTestId(`follower-${MOCK_LOGINS.followerA}`);
    const multiplier = within(card).getByLabelText(/lot multiplier/i);
    await userEvent.clear(multiplier);
    await userEvent.type(multiplier, '0.25');
    await userEvent.click(screen.getByRole('button', { name: /^save$/i }));
    await waitFor(async () => {
      const saved = await backend.settings();
      expect(saved?.followers.find((f) => f.login === MOCK_LOGINS.followerA)?.multiplier).toBe(0.25);
    });
  });

  it('saves a renamed account and shows the name on the dashboard', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    await userEvent.click(await screen.findByText('Copy settings'));
    const card = await screen.findByTestId(`follower-${MOCK_LOGINS.followerB}`);
    await userEvent.type(within(card).getByLabelText('Name'), 'Swing 200k');
    await userEvent.click(screen.getByRole('button', { name: /^save$/i }));
    await waitFor(async () => expect((await backend.settings())?.names?.[String(MOCK_LOGINS.followerB)]).toBe('Swing 200k'));
    // Existing names are kept.
    expect((await backend.settings())?.names?.[String(MOCK_LOGINS.master)]).toBe('FTMO 10k Challenge');
    await userEvent.click(screen.getByText('Dashboard'));
    expect(await screen.findByText('Swing 200k')).toBeInTheDocument();
  });

  it('shows when the access token expires and whether it renews soon', async () => {
    const { unmount } = render(<App backend={createMockBackend({ autoplay: false })} />);
    await userEvent.click(await screen.findByText('Settings'));
    const info = await screen.findByTestId('token-expiry');
    expect(info).toHaveTextContent(/Expires .*\(in 29 days\)/);
    expect(within(info).getByText('Valid')).toBeInTheDocument();
    unmount();

    render(<App backend={createMockBackend({ autoplay: false, tokenDaysLeft: 3 })} />);
    await userEvent.click(await screen.findByText('Settings'));
    expect(within(await screen.findByTestId('token-expiry')).getByText('Renews soon')).toBeInTheDocument();
  });

  it('hides token expiry when signed out', async () => {
    render(<App backend={createMockBackend({ autoplay: false, signedIn: false })} />);
    await userEvent.click(await screen.findByText('Settings'));
    expect(await screen.findByText('Not signed in')).toBeInTheDocument();
    expect(screen.queryByTestId('token-expiry')).toBeNull();
  });

  it('switches the color palette and remembers it', async () => {
    window.localStorage.clear();
    render(<App backend={createMockBackend({ autoplay: false })} />);
    await userEvent.click(await screen.findByText('Settings'));
    const iris = await screen.findByTestId('palette-iris');
    expect(screen.getByTestId('palette-indigo')).toHaveAttribute('aria-pressed', 'true');
    await userEvent.click(iris);
    expect(iris).toHaveAttribute('aria-pressed', 'true');
    expect(window.localStorage.getItem('copier.palette')).toBe('iris');
  });

  it('blocks saving an invalid multiplier', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    await userEvent.click(await screen.findByText('Copy settings'));
    const card = await screen.findByTestId(`follower-${MOCK_LOGINS.followerA}`);
    const multiplier = within(card).getByLabelText(/lot multiplier/i);
    await userEvent.clear(multiplier);
    await userEvent.click(screen.getByRole('button', { name: /^save$/i }));
    expect(await within(card).findByText('Must be greater than 0')).toBeInTheDocument();
    expect((await backend.settings())?.followers[0].multiplier).toBe(1);
  });
});
