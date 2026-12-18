architecture a of e is
  signal valid_0, valid_1, state_2,
      state_3 : std_logic;
begin
  process
  begin
    wait on alpha_signal, beta_signal,
        gamma_signal;
    case state_value is
      when STATE_IDLE | STATE_READ
          | STATE_WRITE | STATE_DONE =>
        null;
    end case;
  end process;
end;
