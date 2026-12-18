library ieee;
use ieee.std_logic_1164.all;
use ieee.numeric_std.all;

package util_pkg is
  constant WIDTH    : natural := 8;
  constant DEFERRED : natural;
  type word_array is array (natural range <>) of std_logic_vector(WIDTH - 1 downto 0);
  function log2ceil (n : natural) return natural;
  procedure clear (signal s : out std_logic_vector);
  impure function next_random return natural;
end package util_pkg;

package body util_pkg is
  constant DEFERRED : natural := 4;
  function log2ceil (n : natural) return natural is
    variable r : natural := 0;
  begin
    while 2 ** r < n loop
      r := r + 1;
    end loop;
    return r;
  end function;
  procedure clear (signal s : out std_logic_vector) is
  begin
    s <= (s'range => '0');
  end procedure clear;
  impure function next_random return natural is
  begin
    return 4;
  end function;
end package body util_pkg;
