import finance


print("Tax:", finance.calculate_tax(125.0))
print("Eligible:", "yes" if finance.eligible(125.0) else "no")
