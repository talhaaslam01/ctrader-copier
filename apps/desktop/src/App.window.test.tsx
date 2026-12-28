import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { createMockBackend, MOCK_LOGINS } from './api/mock';
import App from './App';

const stateOf = (master: number) => screen.getByTestId(`state-${master}`);

beforeEach(() => window.localStorage.clear());

describe('updates', () => {
  it('installs in the background and restarts only when asked, with the copier stopped', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    expect(await screen.findByText(/Version 0\.1\.0/)).toBeInTheDocument();
    await waitFor(() => expect(screen.getByTestId('update-badge')).toHaveTextContent('Restart to update · v0.2.0'));
    expect(backend.restarts).toHaveLength(0);

    // While a set runs, restarting is not possible.
    await backend.start(MOCK_LOGINS.master, false);
    await waitFor(() => expect(stateOf(MOCK_LOGINS.master)).toHaveTextContent('Dry run'));
    await userEvent.click(screen.getByTestId('update-badge'));
    expect(await screen.findByTestId('update-notes')).toHaveTextContent('Trade history');
    const restart = screen.getByRole('button', { name: /restart to update/i });
    expect(restart).toBeDisabled();
    await backend.stop(MOCK_LOGINS.master);
    await waitFor(() => expect(restart).toBeEnabled());
    await userEvent.click(restart);
    expect(backend.restarts).toHaveLength(1);
    // Checked today: no automatic check on the next start.
    expect(Number(window.localStorage.getItem('copier.updateCheckedAt'))).toBeGreaterThan(0);
  });

  it('are only announced when automatic installing is off', async () => {
    window.localStorage.setItem('copier.updateAuto', 'off');
    const backend = createMockBackend({ autoplay: false });
    const install = vi.spyOn(backend, 'installUpdate');
    render(<App backend={backend} />);
    expect(await screen.findByTestId('update-badge')).toHaveTextContent('Update available · v0.2.0');
    expect(install).not.toHaveBeenCalled();
    await userEvent.click(screen.getByTestId('update-badge'));
    await userEvent.click(await screen.findByRole('button', { name: /install v0\.2\.0/i }));
    expect(await screen.findByTestId('update-ready')).toHaveTextContent('v0.2.0 is installed');
  });

  it('offer the download page when the app cannot install them', async () => {
    const backend = createMockBackend({ autoplay: false, updateInstallable: false });
    const install = vi.spyOn(backend, 'installUpdate');
    render(<App backend={backend} />);
    await userEvent.click(await screen.findByTestId('update-badge'));
    await userEvent.click(await screen.findByRole('button', { name: /download v0\.2\.0/i }));
    expect(backend.openedUrls[0]).toContain('/releases/tag/v0.2.0');
    expect(install).not.toHaveBeenCalled();
  });

  it('show why installing failed and offer the download page', async () => {
    const backend = createMockBackend({ autoplay: false });
    vi.spyOn(backend, 'installUpdate').mockRejectedValue('update: the release\'s signature is not valid');
    render(<App backend={backend} />);
    await userEvent.click(await screen.findByTestId('update-badge'));
    expect(await screen.findByText(/signature is not valid/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /open the download page/i }));
    expect(backend.openedUrls).toHaveLength(1);
  });
});

describe('window and tray', () => {
  it('has its own title bar buttons and says when the window can be shown', async () => {
    const backend = createMockBackend({ autoplay: false });
    const ready = vi.spyOn(backend, 'uiReady');
    const close = vi.spyOn(backend.window, 'close');
    render(<App backend={backend} />);
    await waitFor(() => expect(ready).toHaveBeenCalled());
    await userEvent.click(screen.getByRole('button', { name: 'Maximize' }));
    await userEvent.click(await screen.findByRole('button', { name: 'Restore' }));
    expect(await screen.findByRole('button', { name: 'Maximize' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Close' }));
    expect(close).toHaveBeenCalledTimes(1);
  });

  it('collapses the sidebar to icons and remembers it', async () => {
    const { unmount } = render(<App backend={createMockBackend({ autoplay: false })} />);
    expect(await screen.findByText(/^Version/)).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Collapse sidebar' }));
    expect(screen.queryByText(/^Version/)).not.toBeInTheDocument();
    // Pages and the update notice still work from the icons.
    await userEvent.click(screen.getByLabelText('History'));
    expect(await screen.findByText('Trade history')).toBeInTheDocument();
    await userEvent.click(await screen.findByRole('button', { name: /v0\.2\.0/ }));
    expect(await screen.findByText('Appearance')).toBeInTheDocument();
    unmount();

    render(<App backend={createMockBackend({ autoplay: false })} />);
    await userEvent.click(screen.getByRole('button', { name: 'Expand sidebar' }));
    expect(await screen.findByText(/^Version/)).toBeInTheDocument();
    expect(window.localStorage.getItem('copier.sidebar')).toBe('expanded');
  });

  it('goes back and forward through the visited pages', async () => {
    render(<App backend={createMockBackend({ autoplay: false })} />);
    const back = screen.getByRole('button', { name: 'Back' });
    const forward = screen.getByRole('button', { name: 'Forward' });
    expect(back).toBeDisabled();
    expect(forward).toBeDisabled();
    await userEvent.click(screen.getByText('Settings'));
    await userEvent.click(screen.getByText('Copy settings'));
    await userEvent.click(back);
    expect(await screen.findByText('Appearance')).toBeInTheDocument();
    await userEvent.click(back);
    expect(await screen.findByRole('heading', { name: 'Dashboard' })).toBeInTheDocument();
    expect(back).toBeDisabled();
    await userEvent.click(forward);
    expect(await screen.findByText('Appearance')).toBeInTheDocument();
    // Opening another page drops what was ahead.
    await userEvent.click(screen.getByText('Activity'));
    expect(forward).toBeDisabled();
  });

  it('opens on the dashboard from the tray; Back returns to the earlier page', async () => {
    const backend = createMockBackend({ autoplay: false });
    render(<App backend={backend} />);
    await userEvent.click(screen.getByText('Settings'));
    await screen.findByText('Appearance');
    act(() => backend.emitWindowShown());
    expect(await screen.findByRole('heading', { name: 'Dashboard' })).toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: 'Back' }));
    expect(await screen.findByText('Appearance')).toBeInTheDocument();
  });

  it('has a right-click menu only in text fields', () => {
    render(<App backend={createMockBackend({ autoplay: false })} />);
    // fireEvent returns false when the default action (the menu) was prevented.
    expect(fireEvent.contextMenu(screen.getByText('Settings'))).toBe(false);
    const field = (html: string) => {
      const host = document.body.appendChild(document.createElement('div'));
      host.innerHTML = html;
      const kept = fireEvent.contextMenu(host.firstElementChild!);
      host.remove();
      return kept;
    };
    expect(field('<input>')).toBe(true);
    expect(field('<input type="password">')).toBe(true);
    expect(field('<textarea></textarea>')).toBe(true);
    expect(field('<input readonly>')).toBe(false);
    expect(field('<input type="checkbox">')).toBe(false);
  });

  it('"Go live…" in the tray opens the confirmation; nothing starts by itself', async () => {
    const backend = createMockBackend({ autoplay: false });
    const start = vi.spyOn(backend, 'start');
    render(<App backend={backend} />);
    await screen.findByTestId(`set-${MOCK_LOGINS.master2}`);
    await userEvent.click(screen.getByText('Settings'));
    await screen.findByText('Appearance');
    backend.emitGoLive(MOCK_LOGINS.master2);
    const dialog = await screen.findByRole('dialog');
    expect(within(dialog).getByRole('button', { name: /start live copying/i })).toBeInTheDocument();
    // Dismissed: it does not come back.
    await userEvent.click(within(dialog).getByRole('button', { name: /cancel/i }));
    await waitFor(() => expect(screen.queryByRole('dialog')).not.toBeInTheDocument());
    expect(start).not.toHaveBeenCalled();
    expect(stateOf(MOCK_LOGINS.master2)).toHaveTextContent('Stopped');
  });
});
