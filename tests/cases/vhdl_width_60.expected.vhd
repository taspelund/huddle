architecture rtl of w is
begin
  result <= std_logic_vector(
    unsigned(operand_a) + unsigned(operand_b)
        + unsigned(carry)
  );
  valid  <= request_valid and grant_ready
      and not fifo_full_flag and enable_input;
  u_long : entity work.component_with_long_name
    port map (
      clock_input => clk,
      reset_input => rst,
      data        => d
    );
  process (clk)
  begin
    if rising_edge(clk)
        and enable_signal_with_long_name = '1'
        and other_long_condition = '1' then
      accumulator <= accumulator + resize(
            signed(sample_input), accumulator'length
          );
    end if;
  end process;
end architecture;
