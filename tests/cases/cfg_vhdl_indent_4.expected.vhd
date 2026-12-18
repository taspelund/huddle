entity e is
    port (
        clk : in  std_logic;
        q   : out std_logic
    );
end;
architecture rtl of e is
begin
    process (clk)
    begin
        if rising_edge(clk) then
            q <= not q;
        end if;
    end process;
end;
