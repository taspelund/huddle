library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

-- A counter with a synchronous reset.
entity counter is
  generic (
    WIDTH       : natural := 8;
    RESET_VALUE : integer := 0
  );
  port (
    clk, rst : in  std_logic;
    en       : in  std_logic;  -- count enable
    count    : out std_logic_vector(WIDTH - 1 downto 0)
  );
end entity counter;

architecture rtl of counter is
  signal cnt     : unsigned(WIDTH - 1 downto 0) := (others => '0');
  signal wrapped : std_logic;
  type state_t is (IDLE, RUN, DONE);
  constant MAX : unsigned(WIDTH - 1 downto 0) := (others => '1');
begin
  process (clk) is
  begin
    if rising_edge(clk) then
      if rst = '1' then
        cnt <= to_unsigned(RESET_VALUE, WIDTH);
      elsif en = '1' then
        cnt <= cnt + 1;
      else
        null;
      end if;
    end if;
  end process;

  count   <= std_logic_vector(cnt);
  wrapped <= '1' when cnt = MAX and en = '1' else '0';

  with state select led <= "00" when IDLE, "01" when RUN, "11" when others;

  u_sub : entity work.sub(rtl)
    generic map (
      W => WIDTH
    )
    port map (
      clk => clk,
      rst => rst,
      q   => open
    );

  gen_bits : for i in 0 to WIDTH - 1 generate
    bits(i) <= cnt(i) xor cnt(i + 1);
  end generate gen_bits;

  decode : process (all)
  begin
    case sel is
      when "00"        => y <= a;
      when "01" | "10" => y <= b;
      when others =>
        y <= c;
        z <= d;
    end case;
  end process decode;

  masked <=
      -- only the low bits are valid here
      data and mask;
end architecture rtl;
