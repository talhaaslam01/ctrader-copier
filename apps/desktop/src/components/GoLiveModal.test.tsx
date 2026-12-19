import { screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';
import { renderWithProviders } from '../test/render';
import { GoLiveModal } from './GoLiveModal';

describe('GoLiveModal', () => {
  it('only enables live copying once the exact master login is typed', async () => {
    const onConfirm = vi.fn().mockResolvedValue(undefined);
    renderWithProviders(<GoLiveModal opened onClose={() => {}} masterLogin={5100001} followerCount={2} onConfirm={onConfirm} />);
    const button = screen.getByRole('button', { name: /start live copying/i });
    const input = screen.getByLabelText(/type the master login/i);
    expect(button).toBeDisabled();

    await userEvent.type(input, '5100002');
    expect(button).toBeDisabled();
    await userEvent.clear(input);
    await userEvent.type(input, '5100001');
    expect(button).toBeEnabled();

    await userEvent.click(button);
    expect(onConfirm).toHaveBeenCalledWith(5100001);
  });

  it('shows the backend error and stays open', async () => {
    const onClose = vi.fn();
    const onConfirm = vi.fn().mockRejectedValue('live mode not started: type the master login (5100001) to confirm');
    renderWithProviders(<GoLiveModal opened onClose={onClose} masterLogin={5100001} followerCount={1} onConfirm={onConfirm} />);
    await userEvent.type(screen.getByLabelText(/type the master login/i), '5100001');
    await userEvent.click(screen.getByRole('button', { name: /start live copying/i }));
    expect(await screen.findByText(/live mode not started/)).toBeInTheDocument();
    expect(onClose).not.toHaveBeenCalled();
  });
});
