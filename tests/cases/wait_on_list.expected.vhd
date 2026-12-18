architecture a of e is
begin
  process
  begin
    wait on a, b;
    wait on alpha_signal, beta_signal, gamma_signal, delta_signal, epsilon_signal, zeta_signal until
        done = '1';
  end process;
end;
