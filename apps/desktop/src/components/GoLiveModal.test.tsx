import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../test/render';
import { GoLiveModal } from './GoLiveModal';

describe('GoLiveModal', () => {
  it('starts live copying with one explicit click, nothing to type', async () => {
    const onConfirm = vi.fn().mockResolvedValue(undefined);
    renderWithProviders(<GoLiveModal opened onClose={() => {}} masterLabel="FTMO 10k (5100001)" followerCount={2} onConfirm={onConfirm} />);
    expect(screen.getByText(/FTMO 10k \(5100001\)/)).toBeInTheDocument();
    expect(screen.queryByRole('textbox')).not.toBeInTheDocument();
    await userEvent.click(screen.getByRole('button', { name: /start live copying/i }));
    expect(onConfirm).toHaveBeenCalledTimes(1);
  });

  it('shows the backend error and stays open', async () => {
    const onClose = vi.fn();
    const onConfirm = vi.fn().mockRejectedValue('this set is already running');
    renderWithProviders(<GoLiveModal opened onClose={onClose} masterLabel="5100001" followerCount={1} onConfirm={onConfirm} />);
    await userEvent.click(screen.getByRole('button', { name: /start live copying/i }));
    expect(await screen.findByText(/already running/)).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
  });
});
