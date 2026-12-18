architecture rtl of e is
begin
  y      <= a when c = '1' else b when d = '1' else e;
  result <= operand_a + operand_b when sel = "00" else
            operand_a - operand_b when sel = "01" else
            operand_a and operand_b when sel = "10" else
            (others => '0');
  valid  <= '1' when (state = S_IDLE) and (fifo_avail = '1') and (request_pending = '1')
          and (enable = '1') else '0';
  cause  <=
      -- synchronous exceptions
      trap_a when exc(0) = '1' else
      trap_b when exc(1) = '1' else
      trap_none;
end architecture;
