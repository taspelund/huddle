-- File header.
library ieee;  -- the library
use ieee.std_logic_1164.all;

entity e is
  -- generics
  generic (
    W : natural := 8  -- width
  );
  port (
    clk : in  std_logic;  -- clock
    -- data group
    d   : in  std_logic_vector(W - 1 downto 0);
    q   : out std_logic_vector(W - 1 downto 0)  -- output
    -- after the last port
  );
end entity;

architecture rtl of e is
  signal s           : std_logic;  -- trailing s
  signal longer_name : std_logic;  -- trailing longer
begin
  process (clk)  -- after sensitivity list
  begin
    if rising_edge(clk) then  -- after then
      q <= d;                 -- after statement
    -- before else
    else
      null;
    end if;
  end process;
  /* VHDL-2008 block comment */
  u : entity work.sub
    port map (
      a => s,  -- first
      -- between
      b => longer_name
    );
end architecture;  -- end
