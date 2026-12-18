architecture rtl of seq is
begin
  main : process (clk, rst) is
    variable count : integer range 0 to 15 := 0;
  begin
    if rst = '1' then
      count := 0;
      state <= S_IDLE;
    elsif rising_edge(clk) then
      case state is
        when S_IDLE         =>
          if start = '1' then
            state <= S_RUN;
          end if;
        when S_RUN | S_WAIT => count := count + 1;
        when 0 to 3         => null;
        when others         => state <= S_IDLE;
      end case;
      for i in 0 to 7 loop
        next when mask(i) = '0';
        exit when i = limit;
        acc(i) <= acc(i) + data(i);
      end loop;
      while count > 0 loop
        count := count - 1;
      end loop;
      outer : loop
        exit outer;
      end loop outer;
    end if;
  end process main;

  stim : process
  begin
    wait until rising_edge(clk);
    wait for 10 ns;
    wait on a, b;
    assert count < 16 report "overflow: " & integer'image(count) severity error;
    report "done" severity note;
    do_something(a, b => c);
    wait;
  end process;
end architecture;
